//! Lantern Tide. Eight drawings of a flying koi swim over a harbor at dusk.
//! Its tail beats on threes while the camera and three planes move on ones.

use super::*;
use crate::three::world::cels;
use tiny_skia::Stroke;

const TITLE: &str = "Lantern Tide";
const LENGTH: u32 = 96;
const GOLD: u32 = 0xffc65e;
const IVORY: u32 = 0xfff6ca;
const PINE: u32 = 0x10223b;
const RED: u32 = 0xcd3149;

fn curve([x, y]: [f32; 2], segments: &[[f32; 6]]) -> PathBuilder {
    let mut path = PathBuilder::new();
    path.move_to(x, y);
    for &[a, b, c, d, x, y] in segments {
        path.cubic_to(a, b, c, d, x, y);
    }
    path
}

impl Sheet {
    fn silk(&mut self, color: u32, start: [f32; 2], segments: &[[f32; 6]]) {
        self.fill(curve(start, segments), Shader::SolidColor(rgb(color)));
    }

    fn thread(&mut self, color: u32, width: f32, start: [f32; 2], segment: [f32; 6]) {
        let mut paint = Paint::default();
        paint.set_color(rgb(color));
        self.pixels.stroke_path(
            &curve(start, &[segment]).finish().unwrap(),
            &paint,
            &Stroke {
                width,
                ..Stroke::default()
            },
            self.transform,
            None,
        );
    }

    fn glow(&mut self, x: f32, y: f32, radius: f32, color: u32) {
        let [_, r, g, b] = color.to_be_bytes();
        for i in 1..=16 {
            let mut path = PathBuilder::new();
            path.push_circle(x, y, radius * i as f32 / 16.);
            self.fill(path, Shader::SolidColor(Color::from_rgba8(r, g, b, 26 - i)));
        }
    }

    fn moonrise(&mut self) {
        self.wash(
            -24.,
            273.,
            [0x171640, 0x24688a, 0xffb078],
            &[-240, -150, 990, -150, 990, 540, -240, 540],
        );
        for i in 0..112 {
            let x = (i * 307 % 953) as f32 - 91.;
            let y = (i * i * 31 % 241) as f32 - 59.;
            self.dot(
                if i % 3 == 0 { GOLD } else { 0x9bd9df },
                x,
                y,
                0.6 + (i % 5) as f32 * 0.18,
            );
        }
        self.glow(241., 105., 120., 0xffc480);
        self.dot(GOLD, 241., 105., 47.);
        self.dot(IVORY, 241., 105., 45.);
        for (x, y, w) in [
            (51, 130, 182),
            (244, 96, 127),
            (345, 60, 87),
            (520, 159, 286),
        ] {
            self.cut(
                0x83b9be,
                &[
                    x,
                    y,
                    x + w / 3,
                    y - 2,
                    x + w / 2,
                    y - 5,
                    x + 2 * w / 3,
                    y - 3,
                    x + w,
                    y,
                    x + w / 2,
                    y + 2,
                ],
            );
        }
    }

    fn islands(&mut self) {
        self.wash(
            120.,
            275.,
            [0x355682, 0x627696, 0xf99984],
            &[
                -200, 136, 28, 178, 95, 151, 176, 207, 217, 193, 275, 221, 324, 183, 357, 197, 414,
                163, 512, 223, 572, 194, 603, 201, 710, 134, 840, 169, 970, 144, 970, 418, -200,
                418,
            ],
        );
        self.wash(
            175.,
            282.,
            [0x1d4969, 0x346985, 0x6c8399],
            &[
                -200, 180, -17, 134, 62, 191, 128, 205, 176, 233, 209, 221, 287, 247, 359, 250,
                466, 218, 498, 226, 582, 188, 642, 205, 774, 152, 960, 179, 960, 393, -200, 393,
            ],
        );
    }

    fn harbor(&mut self) {
        // Warm light on the water breaks into longer ripples near the lens.
        self.wash(
            284.,
            450.,
            [0x428999, 0x184e72, 0x14274c],
            &[-200, 281, 965, 281, 965, 567, -200, 567],
        );
        for i in 0..242 {
            let x = (i * 281 % 1013) as i16 - 124;
            let y = (i * i * 13 % 233) as i16 + 282;
            let w = (y - 200) / 6 + x % 9;
            let ink = [0x3d8498, 0x245376, 0x215d81, 0x183959][i as usize % 4];
            self.cut(ink, &[x - w, y, x + 2, y - 1, x + w, y, x, y + 1]);
        }
        for (center, depth, light) in [(236, 130, IVORY), (625, 99, 0xff9971), (112, 62, GOLD)] {
            for i in 0..59 {
                let y = 284 + (i * i * 7 % depth);
                let spread = (y - 260) / 3;
                let x = center + i * 37 % (2 * spread) - spread;
                let w = 3 + (i * 19 % 16);
                let shade = if i % 3 == 0 { light } else { 0xd89278 };
                self.cut(
                    shade,
                    &[x - w, y, x + w, y - 1, x + w + 2, y + 1, x - 3, y + 1],
                );
            }
        }
        for i in 0..48 {
            let x = i * 23 - 151;
            let y = 270 - (i * 17 % 23) + (x - 348_i16).abs().min(300) / -18;
            let ink = [0x17314d, 0x1f3a57, 0x28506a][i as usize % 3];
            self.cut(ink, &[x - 13, y, x + 12, y, x + 12, 283, x - 13, 283]);
            self.cut(
                PINE,
                &[
                    x - 18,
                    y + 1,
                    x - 8,
                    y - 4,
                    x,
                    y - 10,
                    x + 12,
                    y - 3,
                    x + 17,
                    y + 2,
                ],
            );
            for j in 0..3 {
                let left = x - 9 + j * 6;
                if (i + j * 3) % 5 < 3 {
                    self.cut(
                        GOLD,
                        &[left, y + 4, left + 3, y + 4, left + 3, y + 10, left, y + 10],
                    );
                }
            }
        }
        // A beacon with swept eaves, a gilded finial and light behind each slat.
        let x = 617;
        self.cut(
            PINE,
            &[x - 22, 282, x - 7, 166, x, 133, x + 7, 166, x + 26, 282],
        );
        self.dot(GOLD, x as f32, 139., 2.5);
        for i in 0..4 {
            let y = 172 + i * 26;
            let w = 22 + i * 6;
            self.cut(PINE, &[x - w, y, x + w, y, x + w, y + 30, x - w, y + 30]);
            for j in -3..=3 {
                let a = x + j * w / 4;
                self.cut(
                    0xffad5c,
                    &[a - 2, y + 7, a + 2, y + 7, a + 2, y + 18, a - 2, y + 18],
                );
            }
            self.cut(
                PINE,
                &[
                    x - w - 17,
                    y - 8,
                    x - w,
                    y - 10,
                    x,
                    y - 25,
                    x + w,
                    y - 10,
                    x + w + 17,
                    y - 8,
                    x + w + 8,
                    y - 2,
                    x + w,
                    y + 4,
                    x - w,
                    y + 4,
                    x - w - 9,
                    y - 2,
                ],
            );
            self.cut(
                0x966076,
                &[
                    x - w - 17,
                    y - 8,
                    x - w,
                    y - 7,
                    x + w,
                    y - 7,
                    x + w + 17,
                    y - 8,
                    x + w,
                    y - 4,
                    x - w,
                    y - 4,
                ],
            );
            for side in [-1, 1] {
                self.dot(GOLD, (x + side * (w + 9)) as f32, y as f32, 1.9);
            }
        }
        self.cut(
            PINE,
            &[
                -180, 273, 59, 275, 187, 272, 298, 280, 540, 280, 615, 271, 800, 272, 954, 268,
                954, 286, -180, 286,
            ],
        );
        for i in 0..74 {
            let x = (i * 157 % 906) as f32 - 70.;
            self.dot(if i % 2 == 0 { GOLD } else { 0xff736c }, x, 279., 1.6);
        }
    }

    fn lantern(&mut self, x: f32, y: f32, r: f32) {
        self.glow(x, y, r * 2.8, 0xff6e32);
        self.dot(RED, x, y, r);
        self.dot(0xff732e, x, y, r * 0.83);
        self.dot(GOLD, x, y + r * 0.14, r * 0.62);
        self.dot(IVORY, x, y + r * 0.22, r * 0.39);
        for sign in [-1., 1.] {
            let edge = y + sign * r * 0.92;
            self.thread(
                PINE,
                (r * 0.22).max(1.),
                [x - r * 0.44, edge],
                [x - r * 0.22, edge, x + r * 0.22, edge, x + r * 0.44, edge],
            );
            if r > 10. {
                let dx = sign * r * 0.72;
                self.thread(
                    RED,
                    1.5,
                    [x, y - r],
                    [x + dx, y - r * 0.72, x + dx, y + r * 0.72, x, y + r],
                );
            }
        }
        if r > 10. {
            self.thread(
                GOLD,
                2.,
                [x, y + r],
                [x, y + r * 1.5, x - 3., y + r * 1.4, x - 3., y + r * 1.8],
            );
            self.dot(GOLD, x - 1., y + r * 1.3, 3.);
        }
    }

    fn festival(&mut self) {
        for (x, y, r) in [
            (97., 189., 6.),
            (129., 241., 4.),
            (181., 158., 7.),
            (317., 289., 5.),
            (358., 115., 6.),
            (410., 160., 3.),
            (478., 231., 8.),
            (509., 188., 4.),
            (540., 134., 10.),
            (617., 78., 6.),
            (709., 205., 9.),
            (728., 174., 4.),
        ] {
            self.lantern(x, y, r);
        }
    }

    fn skiff(&mut self) {
        self.cut(
            PINE,
            &[
                299, 198, 324, 209, 428, 209, 461, 198, 448, 213, 434, 222, 334, 222, 312, 215,
            ],
        );
        self.cut(
            0x873b55,
            &[327, 210, 429, 210, 441, 207, 429, 214, 331, 214],
        );
        self.silk(PINE, [347., 209.], &[[349., 157., 410., 157., 412., 209.]]);
        self.cut(0xffab61, &[357, 208, 361, 190, 397, 190, 403, 208]);
        for x in [364, 376, 395] {
            self.cut(PINE, &[x, 189, x + 3, 189, x + 3, 209, x, 209]);
        }
        self.cut(PINE, &[426, 211, 429, 169, 431, 169, 432, 209]);
        self.lantern(430., 172., 9.);
        for i in 0..8 {
            let x = 437 - i * 17;
            let y = 225 + i * 2;
            self.cut(0x71b9bc, &[x - 41, y, x + 16, y - 1, x + 4, y + 1]);
        }
    }

    fn bank(&mut self) {
        self.thread(PINE, 4., [-240., -104.], [2., 108., 158., 28., 286., -83.]);
        self.thread(PINE, 4., [561., -115.], [682., 32., 800., 40., 990., -7.]);
        for (x, y, r, hook) in [
            (-60., 85., 35., 10.),
            (28., 72., 25., 28.),
            (107., 56., 16., 21.),
            (687., 28., 16., -10.),
            (765., 75., 27., 15.),
            (851., 102., 35., 17.),
        ] {
            self.thread(
                PINE,
                2.,
                [x, hook],
                [x, hook + 5., x, y - r, x, y - r * 0.9],
            );
            self.lantern(x, y, r);
        }
        self.cut(
            PINE,
            &[
                -205, 339, 31, 371, 152, 428, 424, 474, 626, 423, 795, 349, 966, 311, 966, 585,
                -205, 585,
            ],
        );
        for i in 0..115 {
            let x = (i * 181 % 1077) as f32 - 153.;
            let y = 491. - (x - 384.).abs() * 0.32;
            let h = 25. + (i * 17 % 68) as f32;
            let lean = 38. * (i as f32 * 1.62).sin();
            let ink = if i % 4 == 0 { 0x165067 } else { PINE };
            self.silk(
                ink,
                [x - 6., y + 28.],
                &[
                    [x - 2., y - h * 0.6, x + lean, y - h * 0.9, x + lean, y - h],
                    [
                        x + lean * 0.6,
                        y - h * 0.38,
                        x + 7.,
                        y - 32.,
                        x + 7.,
                        y + 28.,
                    ],
                ],
            );
        }
    }

    fn koi(&mut self, frame: u32) {
        // The tail tip follows the root a quarter cycle late. The near
        // pectoral fin rows on the opposite beat.
        let phase = std::f32::consts::TAU * frame as f32 / 8.;
        let (wave, flex) = phase.sin_cos();
        let tip = 38. * wave;
        let tail = 229. + 13. * flex;
        let coral = 0xff5936;
        let wine = 0x881f42;
        self.glow(401., 207., 143., 0xff962f);
        for i in 0..17 {
            let x = 105. + (i * 47 % 157) as f32;
            let y = 235. + tip * 0.6 + 36. * (phase + i as f32 * 0.72).sin();
            self.dot(GOLD, x, y, 1. + (i % 3) as f32 * 0.65);
        }
        // Forked tail with a pair of long gold rays.
        for (ink, inset) in [(wine, 0.), (coral, 6.), (GOLD, 13.)] {
            self.silk(
                ink,
                [328., tail],
                &[
                    [
                        277.,
                        tail - 38. + inset,
                        241.,
                        135. + tip + inset,
                        186. + inset,
                        164. + tip + inset,
                    ],
                    [
                        230.,
                        174. + tip + inset,
                        198.,
                        214. + tip,
                        252. + inset,
                        234. + tip * 0.6,
                    ],
                    [
                        216.,
                        254. + tip,
                        213.,
                        282. + tip,
                        166. + inset,
                        306. + tip - inset,
                    ],
                    [
                        250.,
                        322. + tip - inset * 2.,
                        274.,
                        tail + 40. - inset,
                        328.,
                        tail,
                    ],
                ],
            );
        }
        self.thread(
            IVORY,
            3.,
            [307., tail],
            [264., tail - 23., 251., 167. + tip, 192., 166. + tip],
        );
        self.thread(
            IVORY,
            3.,
            [308., tail],
            [252., tail + 23., 243., 299. + tip, 183., 304. + tip],
        );
        self.silk(
            wine,
            [321., 201.],
            &[
                [321., 157., 367., 123., 415., 137.],
                [393., 146., 426., 145., 431., 165.],
            ],
        );
        self.silk(
            coral,
            [327., 197.],
            &[
                [334., 162., 363., 140., 403., 138.],
                [381., 143., 420., 150., 411., 171.],
            ],
        );
        // Broad ivory belly, vermilion back, face mask and scalloped scales.
        self.silk(
            wine,
            [287., tail - 10.],
            &[
                [348., tail - 19., 348., 139., 451., 156.],
                [491., 162., 502., 192., 512., 192.],
                [513., 235., 454., 267., 398., 262.],
                [347., 258., 327., tail + 9., 286., tail + 13.],
            ],
        );
        self.silk(
            IVORY,
            [293., tail - 6.],
            &[
                [349., tail - 20., 352., 146., 451., 161.],
                [482., 166., 499., 191., 507., 195.],
                [497., 247., 412., 279., 345., 242.],
                [329., 235., 315., tail + 6., 291., tail + 9.],
            ],
        );
        self.silk(
            coral,
            [295., tail - 7.],
            &[
                [348., tail - 21., 352., 146., 451., 161.],
                [454., 180., 418., 181., 406., 203.],
                [383., 235., 351., 232., 332., 226.],
                [317., 221., 302., tail + 5., 291., tail + 8.],
            ],
        );
        self.silk(
            GOLD,
            [338., 203.],
            &[
                [366., 182., 381., 143., 451., 161.],
                [409., 157., 381., 199., 338., 203.],
            ],
        );
        self.silk(
            RED,
            [452., 161.],
            &[
                [480., 166., 487., 179., 499., 190.],
                [477., 181., 469., 209., 442., 194.],
            ],
        );
        self.silk(
            GOLD,
            [485., 216.],
            &[
                [465., 238., 437., 254., 399., 252.],
                [439., 263., 480., 239., 485., 216.],
            ],
        );
        for (x, y) in [
            (337., 213.),
            (358., 199.),
            (358., 219.),
            (379., 187.),
            (379., 207.),
            (400., 186.),
        ] {
            self.thread(
                GOLD,
                3.,
                [x, y - 9.],
                [x - 14., y - 7., x - 13., y + 10., x + 2., y + 8.],
            );
        }
        self.thread(
            wine,
            2.5,
            [426., 181.],
            [412., 212., 432., 221., 448., 222.],
        );
        self.thread(wine, 3., [481., 207.], [490., 210., 498., 207., 507., 201.]);
        for (ink, x, y, r) in [
            (wine, 463., 188., 15.),
            (GOLD, 463., 188., 12.),
            (PINE, 466., 187., 9.),
            (IVORY, 469., 183., 3.6),
            (IVORY, 461., 192., 1.5),
        ] {
            self.dot(ink, x, y, r);
        }
        // Fin and trailing barbels.
        let fin = 287. - wave * 26.;
        self.silk(
            wine,
            [430., 218.],
            &[
                [402., 213., 348., fin - 37., 341., fin],
                [394., fin + 7., 423., 251., 430., 218.],
            ],
        );
        self.silk(
            coral,
            [424., 222.],
            &[
                [394., 216., 365., fin - 25., 346., fin - 5.],
                [394., fin - 1., 420., 243., 424., 222.],
            ],
        );
        self.thread(
            GOLD,
            3.,
            [422., 222.],
            [394., 229., 388., fin - 17., 349., fin - 4.],
        );
        self.thread(
            GOLD,
            3.,
            [503., 200.],
            [548., 190., 536., 161. + tip * 0.3, 561., 166. + tip * 0.4],
        );
        self.thread(
            GOLD,
            3.,
            [502., 207.],
            [555., 229., 509., 267., 569., 254. - tip * 0.55],
        );
    }

    fn transfer(self, arena: &mut Arena, layer: EntityId) {
        let bytes = doc::raster_mut(arena, layer).unwrap().bytes_mut().unwrap();
        for (out, src) in bytes
            .as_chunks_mut::<4>()
            .0
            .iter_mut()
            .zip(self.pixels.pixels())
        {
            let pixel = src.demultiply();
            *out = [pixel.red(), pixel.green(), pixel.blue(), pixel.alpha()];
        }
    }
}

// Specify marks in the home shot. Move them in all three world axes so
// the moving camera sees a real change in parallax, even for flat artwork.
fn mark(x: f32, y: f32, z: f32, scale: f32) -> Placement {
    let depth = (4. - z) / 4.;
    let pixel = 3. * depth / SIZE[1] as f32;
    Placement {
        position: [(x - 384.) * pixel, (216. - y) * pixel, z],
        scale: depth * scale,
        ..Placement::default()
    }
}

struct Scene {
    arena: Arena,
    picture: EntityId,
    camera: EntityId,
    harbor: EntityId,
    fish: EntityId,
    drawings: Vec<EntityId>,
}

fn lantern_tide() -> Scene {
    let mut arena = Arena::new();
    let (mut create, picture) = doc::create(&doc::NewPicture {
        name: TITLE.into(),
        width: SIZE[0],
        height: SIZE[1],
        paper: None,
        ..doc::NewPicture::default()
    })
    .unwrap();
    create.apply(&mut arena).unwrap();
    let sky = doc::layers(&arena, picture)[0].id;
    let (mut create, camera) = world::create(&arena, picture, Some(sky)).unwrap();
    create.apply(&mut arena).unwrap();
    let mut blank = Some(sky);
    let mut plane = |name: &str, z: f32, bleed: f32, face: bool, draw: fn(&mut Sheet)| {
        let (add, id) = match blank.take() {
            Some(id) => (world::attach(&arena, picture, camera, id).unwrap(), id),
            None => world::add_plane(&arena, picture, camera).unwrap(),
        };
        add.then(Rename::new(id, name)).apply(&mut arena).unwrap();
        world::place(&arena, camera, id, &mark(384., 216., z, bleed))
            .unwrap()
            .then(world::set_plane_facing(&arena, camera, id, Some(face)).unwrap())
            .apply(&mut arena)
            .unwrap();
        let mut sheet = Sheet::new(bleed);
        draw(&mut sheet);
        sheet.transfer(&mut arena, id);
        id
    };
    plane("Moonrise", -4.5, 1.36, true, Sheet::moonrise);
    plane("Blue islands", -2.4, 1.45, false, Sheet::islands);
    let harbor = plane("Lantern quay", -0.55, 1.35, false, Sheet::harbor);
    let lights = plane("Wishing lights", 0.08, 1., true, Sheet::festival);
    let boat = plane("Night ferry", 0.36, 1., false, Sheet::skiff);
    let koi = plane("Flying koi", 0.8, 1., true, |s| s.koi(0));
    plane("Reed bank", 1.78, 1.62, true, Sheet::bank);
    anim::setup::create_timeline(
        &arena,
        picture,
        24,
        LENGTH,
        &anim::setup::Settings::named(TITLE),
    )
    .apply(&mut arena)
    .unwrap();

    // The first drawing becomes cel 1. Reuse the same eight drawings for
    // every cycle so changing any one pose updates all four tail beats.
    let (mut convert, fish, row) = cels::convert(&arena, picture, camera, koi).unwrap();
    convert.apply(&mut arena).unwrap();
    let mut drawings = vec![koi];
    for i in 1..8 {
        let (mut add, cel, at) = cels::new_cel(&arena, picture, camera, fish, i * 3).unwrap();
        assert_eq!(at, i * 3);
        add.apply(&mut arena).unwrap();
        let mut sheet = Sheet::new(1.);
        sheet.koi(i);
        sheet.transfer(&mut arena, cel);
        drawings.push(cel);
    }
    let mut sequence = anim::timeline(&arena, picture).unwrap().clone();
    let rate = sequence.rate;
    for frame in (24..LENGTH).step_by(3) {
        let cel = drawings[(frame as usize / 3) % drawings.len()];
        sequence = anim::assign(&sequence, row, frame, Some(cel), picture, LENGTH);
    }
    anim::set(picture, sequence, "Repeat the tail beat")
        .apply(&mut arena)
        .unwrap();

    for (frame, yaw, pitch, pan, distance) in
        [(0, -6.5, -1., 0.04, 4.12), (95, 7., 1.2, -0.04, 3.83)]
    {
        let view = View3D {
            yaw,
            pitch,
            distance,
            pan: [pan, 0.],
            ..world::home()
        };
        motion::key_camera(
            &arena,
            camera,
            Time::from_frames(frame, rate),
            &view,
            Ease::Smooth,
        )
        .apply(&mut arena)
        .unwrap();
    }
    for (id, frame, x, y, z, scale) in [
        (boat, 0, 525., 341., 0.36, 0.9),
        (boat, 95, 333., 351., 0.5, 1.),
        (lights, 0, 366., 220., 0.08, 1.),
        (lights, 95, 402., 138., 0.17, 1.),
        (fish, 0, 182., 240., 0.65, 0.65),
        (fish, 23, 283., 177., 0.84, 0.78),
        (fish, 47, 389., 153., 1.2, 0.93),
        (fish, 71, 483., 166., 1.12, 0.84),
        (fish, 95, 574., 111., 0.79, 0.68),
    ] {
        motion::key_placement(
            &arena,
            id,
            Time::from_frames(frame, rate),
            &mark(x, y, z, scale),
            Ease::Smooth,
        )
        .apply(&mut arena)
        .unwrap();
    }
    Scene {
        arena,
        picture,
        camera,
        harbor,
        fish,
        drawings,
    }
}

#[test]
#[ignore = "writes Lantern Tide.sue, a silent H.264 and three PNGs to SUE_LANTERN_TRIAL"]
fn write_lantern_trial() {
    let Some(folder) = std::env::var_os("SUE_LANTERN_TRIAL") else {
        return;
    };
    let dir = std::path::PathBuf::from(folder);
    std::fs::create_dir_all(&dir).unwrap();
    let Scene {
        arena,
        picture,
        camera,
        harbor,
        fish,
        drawings,
    } = lantern_tide();
    let path = dir.join(format!("{TITLE}.sue"));
    let mut file = SueFile::new();
    file.set_arena(&arena);
    std::fs::write(&path, file.to_bytes()).unwrap();
    let loaded = SueFile::from_bytes(&std::fs::read(path).unwrap())
        .unwrap()
        .arena(&sue_model::registry())
        .unwrap();
    assert!(world::faces_camera(&loaded, camera, fish));
    assert!(!world::faces_camera(&loaded, camera, harbor));
    for frame in 0..LENGTH {
        assert_eq!(
            cels::held(&loaded, picture, fish, frame),
            Some(drawings[(frame as usize / 3) % drawings.len()])
        );
    }
    let mut frames = movie(loaded, picture);
    frames.frames = 0..LENGTH;
    let [start, end] = [0, i64::from(LENGTH - 1)].map(|f| {
        let t = Time::from_frames(f, frames.sequence.rate);
        let view = motion::camera_at(&frames.arena, camera, t).unwrap();
        let at = motion::placement_at(&frames.arena, fish, t).unwrap();
        (view.yaw, at.position[0])
    });
    assert!(start.0 < 0. && end.0 > 0. && start.1 < 0. && end.1 > 0.);

    // Check the projected cel is visible independently of the camera,
    // ferry and lantern movements. Clear only that drawing in a separate
    // copy, then compare it against the intact reloaded project.
    let mut check = movie(arena, picture);
    check.frames = 0..LENGTH;
    let centers = [0, 41, 95].map(|index| {
        let tile = frames.render(index).unwrap();
        assert!(tile == check.render(index).unwrap());
        let cel = cels::held(&check.arena, picture, fish, index as u32).unwrap();
        doc::raster_mut(std::sync::Arc::make_mut(&mut check.arena), cel)
            .unwrap()
            .bytes_mut()
            .unwrap()
            .fill(0);
        let empty = check.render(index).unwrap();
        let pixels = tile.bytes().unwrap().as_chunks::<4>().0;
        assert!(pixels.iter().all(|p| p[3] == 255));
        let (count, sum) = pixels
            .iter()
            .zip(empty.bytes().unwrap().as_chunks::<4>().0)
            .enumerate()
            .filter(|(_, (a, b))| a != b)
            .fold((0, 0), |(count, sum), (i, _)| {
                (count + 1, sum + i % SIZE[0] as usize)
            });
        assert!(count > 1_000, "Frame {index} lost its swimming cel");
        std::fs::write(
            dir.join(format!("{TITLE} {:03}.png", index + 1)),
            sue_io::encode_png(&tile).unwrap(),
        )
        .unwrap();
        sum / count
    });
    assert!(
        centers[0] + 200 < centers[2],
        "The koi must cross the harbor: {centers:?}"
    );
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
        range: Range::Frames(1, LENGTH),
    };
    assert_eq!(form.chosen(), sue_io::MovieFormat::Mp4H264);
    let done = write_movie(
        &dir.join(format!("{TITLE}.mp4")),
        &frames,
        &form,
        Steps::NOW,
    )
    .unwrap();
    assert_eq!(done.frames, LENGTH as usize);
    assert!(done.bytes > 0);
}

/// Use the same SUE_TIDE_BENCH directory and SUE_THREADS=1 on both builds.
/// A new grid records 96 raw RGBA frames. Existing grids are read only,
/// including partial baselines. SUE_TIDE_SHRINK=2 exercises the half-size
/// preview and its normal enlargement back to the canvas.
#[test]
#[ignore = "time Lantern Tide projections and record or compare SUE_TIDE_BENCH"]
fn benchmark_lantern_tide() {
    use std::fs;
    use sue_platform::time::Instant;

    let Some(root) = std::env::var_os("SUE_TIDE_BENCH") else {
        return;
    };
    assert_eq!(crate::composite::workers(), 1, "set SUE_THREADS=1");
    let shrink = std::env::var("SUE_TIDE_SHRINK").map_or(1, |s| s.parse::<u32>().unwrap());
    assert!((1..=SIZE[1]).contains(&shrink));
    let [w, h] = SIZE.map(|n| n.div_ceil(shrink));
    let dir = std::path::PathBuf::from(root).join(format!("tide-{w}x{h}-s{shrink}"));
    let record = !dir.try_exists().unwrap();
    let Scene {
        arena,
        picture,
        camera,
        fish,
        drawings,
        ..
    } = lantern_tide();

    // Resolve all animated inputs before starting a timer. Keep the results
    // until the last frame so neither reads nor writes interrupt the run.
    let mut frames = Vec::with_capacity(LENGTH as usize);
    let mut times = Vec::with_capacity(LENGTH as usize);
    for index in 0..LENGTH {
        let frame = anim::frame_view(&arena, picture, index, None, Some(true)).unwrap();
        assert_eq!(
            cels::held(&arena, picture, fish, index),
            Some(drawings[(index as usize / 3) % drawings.len()])
        );
        assert!(frame.world_placement(fish).is_some());
        let view = View3D {
            fast: shrink > 1,
            shrink,
            ..frame.view_3d(camera).expect("animated World Space camera")
        };
        let project = || world::render(&arena, picture, camera, &view, SIZE, Some(&frame), false);
        if index == 0 {
            drop(project().expect("warm up the renderer"));
        }
        let start = Instant::now();
        let output = project();
        times.push(start.elapsed());
        frames.push(output.expect("projected frame"));
    }

    for (index, pair) in frames.windows(2).enumerate() {
        assert!(
            pair[0].bytes() != pair[1].bytes(),
            "repeated frames at {index}"
        );
    }
    if record {
        fs::create_dir_all(dir.parent().unwrap()).unwrap();
        fs::create_dir(&dir).unwrap();
    }
    for (index, frame) in frames.iter().enumerate() {
        check_frame(&dir, record, index, frame.bytes().unwrap());
    }
    report_times(times, [w, h], record, &dir);
}

/// Time the CPU canvas from setting a resolved view through projection,
/// tile composition, caching and display. A faded camera forces the normal
/// blend over the checkerboard. Keep only one previous frame in addition
/// to the compositor, and check every byte outside the timer.
#[test]
#[ignore = "time Lantern Tide canvas and record or compare SUE_TIDE_BENCH"]
fn benchmark_lantern_canvas() {
    use crate::composite::Compositor;
    use sue_platform::time::Instant;

    let Some(root) = std::env::var_os("SUE_TIDE_BENCH") else {
        return;
    };
    assert_eq!(crate::composite::workers(), 1, "set SUE_THREADS=1");
    let shrink = std::env::var("SUE_TIDE_SHRINK").map_or(1, |s| s.parse::<u32>().unwrap());
    assert!((1..=SIZE[1]).contains(&shrink));
    let [w, h] = SIZE.map(|n| n.div_ceil(shrink));
    let Scene {
        arena,
        picture,
        camera,
        ..
    } = lantern_tide();
    for mode in ["opaque", "faded"] {
        let dir = std::path::PathBuf::from(&root).join(format!("canvas-{mode}-{w}x{h}-s{shrink}"));
        let record = !dir.try_exists().unwrap();
        if record {
            std::fs::create_dir_all(&root).unwrap();
            std::fs::create_dir(&dir).unwrap();
        }
        let mut screen = Compositor::new(picture);
        let mut previous = Vec::new();
        let mut times = Vec::with_capacity(LENGTH as usize);
        for index in 0..LENGTH {
            let mut frame = anim::frame_view(&arena, picture, index, None, Some(true)).unwrap();
            let view = View3D {
                fast: shrink > 1,
                shrink,
                ..frame.view_3d(camera).expect("animated World Space camera")
            };
            frame.views_3d.push((camera, view));
            if mode == "faded" {
                frame.opacities.insert(0, (camera, 0.5));
            }
            if index == 0 {
                let mut warm = Compositor::new(picture);
                warm.set_view(Some(frame.clone()));
                assert!(warm.sync(&arena));
            }
            let start = Instant::now();
            screen.set_view(Some(frame));
            let changed = screen.sync(&arena);
            let (pixels, size, _) = screen.display();
            times.push(start.elapsed());
            assert!(
                changed && pixels != previous.as_slice(),
                "held {mode} frame {index}"
            );
            assert_eq!(size, SIZE);
            check_frame(&dir, record, index as usize, pixels);
            previous.clear();
            previous.extend_from_slice(pixels);
        }
        report_times(times, [w, h], record, &dir);
    }
}

fn check_frame(dir: &std::path::Path, record: bool, index: usize, actual: &[u8]) {
    use std::fs;

    let path = dir.join(format!("{index:03}.rgba"));
    assert_eq!(actual.len(), (SIZE[0] * SIZE[1] * 4) as usize);
    if record {
        fs::write(&path, actual).unwrap();
    } else {
        let expected = fs::read(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
        assert_eq!(expected.len(), actual.len(), "frame {index} byte count");
        if let Some(i) = expected.iter().zip(actual).position(|(a, b)| a != b) {
            panic!(
                "frame {index}, RGBA byte {i}: expected {}, got {}",
                expected[i], actual[i]
            );
        }
    }
}

fn report_times(
    mut times: Vec<std::time::Duration>,
    [w, h]: [u32; 2],
    record: bool,
    dir: &std::path::Path,
) {
    use std::time::Duration;

    let total = times.iter().sum::<Duration>().as_secs_f64();
    let count = times.len();
    times.sort_unstable();
    let ms = |rank: usize| times[rank - 1].as_secs_f64() * 1000.;
    let percentile = |p: usize| ms((count * p).div_ceil(100));
    println!(
        "{TITLE}, {count} frames, {w}x{h} grid, 1 worker, {} {}",
        if record { "recorded" } else { "matched" },
        dir.display()
    );
    println!(
        "render {:.3} s, {:.2} fps, ms/frame mean {:.3}, min {:.3}, p50 {:.3}, p90 {:.3}, p95 {:.3}, p99 {:.3}, max {:.3}",
        total,
        count as f64 / total,
        total * 1000. / count as f64,
        ms(1),
        percentile(50),
        percentile(90),
        percentile(95),
        percentile(99),
        ms(count)
    );
}
