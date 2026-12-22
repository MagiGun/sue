//! A small coastal print, drawn with the same plates for the cover and
//! for the editable example. No file, network, clock or font dependency.

use tiny_skia::{
    Color, FillRule, GradientStop, LinearGradient, Paint, PathBuilder, Pixmap, Point, Shader,
    SpreadMode, Transform,
};

pub(super) const SIZE: [u32; 2] = [1600, 720];
pub(super) const PREVIEW: [u32; 2] = [1280, 576];

pub(super) struct Print {
    sheet: Pixmap,
    scale: Transform,
    seed: u32,
}

type Ink = u32;
type Pt = (f32, f32);

/// Each plate is a complete layer. The water covers the foot of the
/// mountains. The small boat and the wooded shore can move independently.
pub(super) const PLATES: [fn(&mut Print); 5] = [
    Print::evening,
    Print::peaks,
    Print::water,
    Print::coast,
    Print::sails,
];

fn color(ink: Ink) -> Color {
    let [_, r, g, b] = ink.to_be_bytes();
    Color::from_rgba8(r, g, b, 255)
}

impl Print {
    pub(super) fn new([w, h]: [u32; 2]) -> Option<Self> {
        Some(Self {
            sheet: Pixmap::new(w, h)?,
            scale: Transform::from_scale(w as f32 / SIZE[0] as f32, h as f32 / SIZE[1] as f32),
            seed: 42,
        })
    }

    // Small irregular cuts and irregularly spaced ripples.
    fn rand(&mut self) -> f32 {
        self.seed = self.seed.wrapping_mul(1664525).wrapping_add(1013904223);
        (self.seed >> 8) as f32 / 16777216.
    }

    /// A little paper tooth. Demultiply the translucent edges, because
    /// Sue's raster layers hold straight alpha.
    pub(super) fn pixels(self) -> Vec<u8> {
        let mut bytes = self.sheet.take();
        let mut seed = 2847_u32;
        for p in bytes.as_chunks_mut::<4>().0 {
            seed = seed.wrapping_mul(22695477).wrapping_add(1);
            let a = i32::from(p[3]);
            if a == 0 {
                continue;
            }
            let tooth = (seed >> 28) as i32 - 7;
            for c in &mut p[..3] {
                let value = (i32::from(*c) * 255 + a / 2) / a;
                *c = (value + tooth / 2).clamp(0, 255) as u8;
            }
        }
        bytes
    }

    fn path(&mut self, path: PathBuilder, ink: Shader<'_>) {
        let paint = Paint {
            shader: ink,
            anti_alias: true,
            ..Paint::default()
        };
        if let Some(path) = path.finish() {
            self.sheet
                .fill_path(&path, &paint, FillRule::Winding, self.scale, None);
        }
    }

    fn shape(&mut self, outline: &[Pt], ink: Shader<'_>) {
        let mut path = PathBuilder::new();
        path.move_to(outline[0].0, outline[0].1);
        for &(x, y) in &outline[1..] {
            path.line_to(x, y)
        }
        path.close();
        self.path(path, ink);
    }

    fn cut(&mut self, ink: Ink, outline: &[Pt]) {
        self.shape(outline, Shader::SolidColor(color(ink)));
    }

    fn wash(&mut self, from: (f32, Ink), to: (f32, Ink), outline: &[Pt]) {
        let stops = vec![
            GradientStop::new(0., color(from.1)),
            GradientStop::new(1., color(to.1)),
        ];
        if let Some(ink) = LinearGradient::new(
            Point::from_xy(0., from.0),
            Point::from_xy(0., to.0),
            stops,
            SpreadMode::Pad,
            Transform::identity(),
        ) {
            self.shape(outline, ink);
        }
    }

    fn evening(&mut self) {
        self.seed = 92;
        self.wash(
            (0., 0xe27b68),
            (410., 0xffe5ab),
            &[(0., 0.), (1600., 0.), (1600., 720.), (0., 720.)],
        );
        let mut sun = PathBuilder::new();
        sun.push_circle(1092., 262., 119.);
        self.path(sun, Shader::SolidColor(color(0xffefbb)));
        for (x, y, width, high) in [
            (670., 103., 377., 23.),
            (813., 131., 222., 10.),
            (1370., 181., 310., 34.),
            (1270., 213., 295., 8.),
            (790., 255., 424., 13.),
            (553., 76., 240., 19.),
            (355., 180., 430., 33.),
            (206., 207., 280., 10.),
            (1460., 57., 420., 21.),
        ] {
            let mut cloud = vec![(x - width * 0.5, y)];
            for i in 1..32 {
                let t = i as f32 / 32.;
                let h = high * (0.78 + 0.3 * (t * 14.).cos() + 0.21 * self.rand());
                cloud.push((x + (t - 0.5) * width, y - 4. * h * t * (1. - t)));
            }
            cloud.push((x + width * 0.5, y - 1.));
            cloud.push((x - width * 0.23, y + high * 0.12));
            self.cut(0xffdb9d, &cloud);
        }
        for (x, y, s) in [
            (842., 156., 1.),
            (884., 131., 0.75),
            (922., 146., 0.52),
            (1263., 247., 0.56),
            (1292., 237., 0.8),
        ] {
            let mut bird = PathBuilder::new();
            bird.move_to(x - 18. * s, y - 5. * s);
            bird.quad_to(x - 9. * s, y - 7. * s, x, y);
            bird.quad_to(x + 7. * s, y - 10. * s, x + 18. * s, y - 10. * s);
            bird.quad_to(x + 6. * s, y - 5. * s, x, y + 4. * s);
            bird.quad_to(x - 8. * s, y - 3. * s, x - 18. * s, y - 5. * s);
            self.path(bird, Shader::SolidColor(color(0x394052)));
        }
    }

    fn ridge(&mut self, base: f32, points: &[Pt], top: Ink, bottom: Ink, rough: f32) {
        let mut cut = vec![(points[0].0, base), points[0]];
        for edge in points.windows(2) {
            let ((x, y), (end, high)) = (edge[0], edge[1]);
            let count = ((end - x).abs() / 6.).ceil().max(1.) as i32;
            for i in 1..count {
                let t = i as f32 / count as f32;
                let jitter = (self.rand() - 0.5) * rough;
                cut.push((x + t * (end - x), y + t * (high - y) + jitter));
            }
            cut.push((end, high));
        }
        cut.push((points[points.len() - 1].0, base));
        let crest = points.iter().map(|p| p.1).fold(base, f32::min);
        self.wash((crest, top), (base, bottom), &cut);
    }

    fn peaks(&mut self) {
        self.seed = 786;
        self.ridge(
            461.,
            &[
                (0., 167.),
                (400., 293.),
                (532., 176.),
                (641., 210.),
                (711., 182.),
                (786., 246.),
                (831., 232.),
                (980., 322.),
                (1030., 302.),
                (1101., 345.),
                (1163., 320.),
                (1202., 333.),
                (1285., 305.),
                (1328., 319.),
                (1440., 210.),
                (1600., 237.),
            ],
            0xaf6363,
            0xf4ae76,
            7.,
        );
        self.cut(
            0xffcb8a,
            &[
                (711., 182.),
                (684., 214.),
                (713., 206.),
                (717., 232.),
                (728., 218.),
                (786., 246.),
            ],
        );
        self.cut(
            0xffd89b,
            &[
                (531., 176.),
                (566., 187.),
                (588., 208.),
                (552., 204.),
                (571., 214.),
                (526., 197.),
            ],
        );
        self.ridge(
            459.,
            &[
                (0., 162.),
                (243., 126.),
                (362., 172.),
                (449., 169.),
                (508., 232.),
                (599., 263.),
                (671., 241.),
                (822., 323.),
                (865., 328.),
                (928., 361.),
                (977., 356.),
                (1060., 388.),
                (1175., 377.),
                (1209., 367.),
                (1260., 354.),
                (1433., 287.),
                (1600., 294.),
            ],
            0x544264,
            0xd78369,
            6.,
        );
        self.ridge(
            457.,
            &[
                (0., 213.),
                (272., 211.),
                (427., 283.),
                (541., 276.),
                (641., 329.),
                (673., 326.),
                (687., 335.),
                (774., 333.),
                (860., 371.),
                (931., 387.),
                (1065., 418.),
                (1193., 450.),
            ],
            0x343750,
            0x826078,
            5.,
        );
        self.ridge(
            455.,
            &[
                (875., 452.),
                (1041., 422.),
                (1179., 410.),
                (1223., 396.),
                (1284., 367.),
                (1314., 363.),
                (1351., 338.),
                (1482., 291.),
                (1600., 255.),
            ],
            0x22374a,
            0x935969,
            5.,
        );
    }

    fn water(&mut self) {
        self.seed = 814;
        self.wash(
            (450., 0xf4a56a),
            (650., 0x17586a),
            &[(0., 450.), (1600., 450.), (1600., 720.), (0., 720.)],
        );
        for n in 0..465 {
            let x = self.rand() * 1600.;
            let t = self.rand();
            let y = 451. + t * t * 265.;
            let length = 10. + self.rand() * (36. + t * 46.);
            let ink = if n % 3 == 0 {
                0x245264
            } else if y < 505. {
                0xfcba76
            } else {
                0x86a2a0
            };
            self.cut(
                ink,
                &[
                    (x, y),
                    (x + length, y - 1.),
                    (x + length * 0.48, y + 1. + t * 1.1),
                ],
            );
        }
        for n in 0..106 {
            let t = self.rand();
            let x = 1092. + (self.rand() - 0.5) * (155. + 128. * t);
            let y = 450. + 207. * t * t;
            let h = 0.6 + t * 3.;
            let length = 6. + self.rand() * (54. - 32. * t);
            self.cut(
                if n % 3 == 0 { 0xffca78 } else { 0xffefa4 },
                &[
                    (x - length, y),
                    (x + length, y - h * 0.3),
                    (x + length * 0.62, y + h),
                    (x - 0.7 * length, y + h * 0.64),
                ],
            );
        }
    }

    fn pine(&mut self, x: f32, base: f32, h: f32, ink: Ink) {
        let peak = base - h;
        let mut branches = Vec::with_capacity(80);
        let levels = if h > 90. { 18 } else { 9 };
        for s in [-1., 1.] {
            let start = branches.len();
            branches.push((x, peak));
            for i in 1..=levels {
                let t = i as f32 / levels as f32;
                let l = h * (0.025 + t * 0.135) * (0.62 + self.rand() * 0.5) * s;
                let b = peak + t * h * 0.88;
                branches.push((x + l * 0.32, b - 0.65 * h / levels as f32));
                branches.push((x + l * 0.67, b - h * 0.024));
                branches.push((x + l, b));
                branches.push((x + l * 0.45, b - h * 0.006));
            }
            branches.push((x + h * s * 0.013, base + 4.));
            if s > 0. {
                branches[start..].reverse()
            }
        }
        self.cut(ink, &branches);
    }

    fn shore(&mut self, ink: Ink, base: f32, slope: &[Pt], high: f32) {
        self.ridge(base, slope, ink, ink, 5.);
        for edge in slope.windows(2) {
            let ((x, y), (end, h)) = (edge[0], edge[1]);
            let mut cx = x;
            while cx < end {
                let cy = y + (h - y) * (cx - x) / (end - x);
                let tree = (0.23 + self.rand() * 0.83) * high * ((base - cy) / 77.).clamp(0.04, 1.);
                self.pine(cx, cy + 3., tree, ink);
                cx += (tree * 0.087).max(4.) + self.rand() * 6.;
            }
        }
    }

    fn coast(&mut self) {
        self.seed = 35;
        self.shore(
            0x33415a,
            468.,
            &[
                (0., 170.),
                (311., 229.),
                (511., 307.),
                (625., 367.),
                (761., 398.),
                (811., 426.),
                (917., 449.),
                (974., 468.),
            ],
            65.,
        );
        self.shore(
            0x22394c,
            488.,
            &[
                (1163., 488.),
                (1216., 459.),
                (1306., 435.),
                (1420., 354.),
                (1523., 323.),
                (1600., 254.),
            ],
            81.,
        );
        self.shore(
            0x10313f,
            528.,
            &[
                (0., 192.),
                (212., 258.),
                (415., 280.),
                (549., 415.),
                (715., 463.),
                (800., 489.),
                (837., 512.),
                (953., 528.),
            ],
            135.,
        );
        self.shore(
            0x0c303d,
            585.,
            &[
                (1291., 585.),
                (1347., 562.),
                (1391., 515.),
                (1473., 477.),
                (1506., 412.),
                (1600., 366.),
            ],
            175.,
        );
        self.pine(1542., 484., 334., 0x0c303d);
        self.pine(1463., 496., 213., 0x0c303d);
        self.pine(538., 466., 263., 0x10313f);
        self.pine(709., 487., 141., 0x10313f);
        self.ridge(
            724.,
            &[
                (0., 358.),
                (372., 462.),
                (567., 589.),
                (804., 652.),
                (913., 718.),
                (1141., 724.),
            ],
            0x061a29,
            0x0c2634,
            13.,
        );
        self.pine(402., 603., 472., 0x081d2b);
        self.pine(279., 553., 509., 0x081d2b);
        self.pine(583., 642., 302., 0x081d2b);
        self.ridge(
            724.,
            &[(1161., 724.), (1393., 655.), (1457., 612.), (1600., 559.)],
            0x081d2b,
            0x0c2634,
            10.,
        );
        self.pine(1572., 579., 377., 0x081d2b);
    }

    fn sails(&mut self) {
        // A small lateen-rigged craft in the light.
        let ink = 0x152f3e;
        self.cut(
            ink,
            &[(1003., 542.), (1153., 542.), (1123., 560.), (1026., 560.)],
        );
        self.cut(
            0xe44f31,
            &[(1012., 550.), (1137., 550.), (1124., 557.), (1025., 557.)],
        );
        self.cut(
            ink,
            &[(1065., 546.), (1070., 353.), (1073., 353.), (1069., 546.)],
        );
        self.cut(
            0xd53722,
            &[
                (1071., 353.),
                (1031., 352.),
                (1047., 346.),
                (1033., 340.),
                (1071., 345.),
            ],
        );
        self.cut(0xfee5ac, &[(1078., 380.), (1146., 533.), (1075., 526.)]);
        self.cut(0xfff6cd, &[(1078., 380.), (1114., 477.), (1076., 518.)]);
        let mut canvas = PathBuilder::new();
        canvas.move_to(1062., 371.);
        canvas.quad_to(1005., 439., 1000., 525.);
        canvas.line_to(1060., 527.);
        canvas.quad_to(1042., 462., 1062., 371.);
        self.path(canvas, Shader::SolidColor(color(0xf5502b)));
        self.cut(
            0xffa54d,
            &[(1060., 378.), (1027., 482.), (1010., 492.), (1022., 452.)],
        );
        self.cut(
            0x173b47,
            &[(1006., 568.), (1139., 565.), (1101., 577.), (1046., 576.)],
        );
        self.cut(
            0xf07142,
            &[(1007., 582.), (1064., 585.), (1052., 591.), (1031., 591.)],
        );
        self.cut(0xffedd0, &[(1085., 585.), (1132., 585.), (1080., 590.)]);
        self.cut(0xffce89, &[(1148., 555.), (1184., 557.), (1123., 558.)]);
    }
}
