//! Last train home. The same marks build a flat preview or eight
//! independent transparent sheets for a new illustration.

mod coat;
mod eyes;
mod fringe;
mod hair;
mod harbor;
mod platform;
mod skin;
mod sky;

use sue_wm::icons::path::{Segment, parse};
use tiny_skia::{
    Color, FillRule, GradientStop, LineCap, LineJoin, LinearGradient, Paint, Path, PathBuilder,
    Pixmap, Point, RadialGradient, Rect, Shader, SpreadMode, Stroke, Transform,
};

pub(super) const SIZE: [u32; 2] = [1600, 720];
pub(super) const PREVIEW: [u32; 2] = [1280, 576];
pub(super) const PLATES: [fn(&mut Print); 8] = [
    Print::sky,
    Print::harbor,
    Print::platform,
    Print::hair,
    Print::skin,
    Print::eyes,
    Print::coat,
    Print::fringe,
];

pub(super) struct Print {
    sheet: Pixmap,
    scale: Transform,
}

// Most swatches are opaque RGB. A nonzero high byte specifies opacity.
fn color(swatch: u32) -> Color {
    let [a, r, g, b] = swatch.to_be_bytes();
    Color::from_rgba8(r, g, b, if a == 0 { 255 } else { a })
}

// Preserve the control points all the way to rasterization. A narrow
// closed shape between two curves makes a stroke with tapered ends.
fn outline(d: &str) -> Path {
    let mut pen = PathBuilder::new();
    for part in parse(d).expect("evening path") {
        pen.move_to(part.start[0], part.start[1]);
        for segment in part.segments {
            match segment {
                Segment::Line([x, y]) => pen.line_to(x, y),
                Segment::Quad([a, b], [x, y]) => pen.quad_to(a, b, x, y),
                Segment::Cubic([a, b], [c, d], [x, y]) => pen.cubic_to(a, b, c, d, x, y),
                Segment::Arc { .. } => unreachable!("evening uses Bezier curves"),
            }
        }
        if part.closed {
            pen.close();
        }
    }
    pen.finish().expect("evening outline")
}

impl Print {
    pub(super) fn new([w, h]: [u32; 2]) -> Option<Self> {
        Some(Self {
            sheet: Pixmap::new(w, h)?,
            scale: Transform::from_scale(w as f32 / SIZE[0] as f32, h as f32 / SIZE[1] as f32),
        })
    }

    /// Sue stores straight alpha. A trace of grain on the painted
    /// pixels softens banding in the sky without fogging clear layers.
    pub(super) fn pixels(self) -> Vec<u8> {
        let mut bytes = self.sheet.take();
        let mut seed = 2371_u32;
        for p in bytes.as_chunks_mut::<4>().0 {
            let a = i32::from(p[3]);
            if a == 0 {
                continue;
            }
            seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
            let grain = ((seed >> 28) as i32 - 8) / 2;
            for c in &mut p[..3] {
                let value = (i32::from(*c) * 255 + a / 2) / a;
                *c = (value + grain).clamp(0, 255) as u8;
            }
        }
        bytes
    }

    fn paint(&mut self, path: &Path, shader: Shader<'_>) {
        let paint = Paint {
            shader,
            anti_alias: true,
            ..Paint::default()
        };
        self.sheet
            .fill_path(path, &paint, FillRule::Winding, self.scale, None);
    }

    fn fill(&mut self, ink: u32, d: &str) {
        self.paint(&outline(d), Shader::SolidColor(color(ink)));
    }

    fn line(&mut self, ink: u32, width: f32, d: &str) {
        let paint = Paint {
            shader: Shader::SolidColor(color(ink)),
            anti_alias: true,
            ..Paint::default()
        };
        let stroke = Stroke {
            width,
            line_cap: LineCap::Round,
            line_join: LineJoin::Round,
            ..Stroke::default()
        };
        self.sheet
            .stroke_path(&outline(d), &paint, &stroke, self.scale, None);
    }

    fn wash(&mut self, [x, y, u, v]: [i16; 4], colors: &[u32], d: &str) {
        let stops = colors
            .iter()
            .enumerate()
            .map(|(i, &ink)| GradientStop::new(i as f32 / (colors.len() - 1) as f32, color(ink)))
            .collect();
        let shader = LinearGradient::new(
            Point::from_xy(x.into(), y.into()),
            Point::from_xy(u.into(), v.into()),
            stops,
            SpreadMode::Pad,
            Transform::identity(),
        )
        .expect("evening wash");
        self.paint(&outline(d), shader);
    }

    fn oval(&mut self, ink: u32, [x, y, rx, ry]: [f32; 4]) {
        let rect = Rect::from_xywh(x - rx, y - ry, 2. * rx, 2. * ry).expect("evening oval");
        let path = PathBuilder::from_oval(rect).expect("evening oval");
        self.paint(&path, Shader::SolidColor(color(ink)));
    }

    fn glow(&mut self, ink: u32, [x, y, rx, ry]: [f32; 4]) {
        let center = Point::from_xy(0., 0.);
        let [_, r, g, b] = ink.to_be_bytes();
        let stops = vec![
            GradientStop::new(0., color(ink)),
            GradientStop::new(1., Color::from_rgba8(r, g, b, 0)),
        ];
        let shader = RadialGradient::new(
            center,
            center,
            1.,
            stops,
            SpreadMode::Pad,
            Transform::from_scale(rx, ry).post_translate(x, y),
        )
        .expect("evening light");
        let rect = Rect::from_xywh(x - rx, y - ry, 2. * rx, 2. * ry).expect("evening bounds");
        self.paint(&PathBuilder::from_rect(rect), shader);
    }
}

impl Print {
    // Cluster shallow ripples at the horizon. Widen the reflection
    // towards the platform, breaking it into short facets of light.
    fn ripples(&mut self) {
        let mut seed = 935_u32;
        let mut rand = || {
            seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
            (seed >> 8) as f32 / 16777216.
        };
        for (ink, count, lit) in [
            (0x65765477, 113, false),
            (0x796894ab, 128, false),
            (0x9cfbaa8d, 141, false),
            (0xc4ffbc6d, 145, true),
            (0xeeffe088, 111, true),
            (0xfffff0b2, 77, true),
        ] {
            let mut marks = PathBuilder::new();
            for _ in 0..count {
                let t = rand();
                let y = 446. + 240. * t * t;
                let x = if lit {
                    533. + (rand() + rand() - 1.) * (95. + 185. * t)
                } else {
                    rand() * 1640. - 20.
                };
                let w = (3. + rand() * rand() * 69.) * (0.56 + t);
                let h = 0.4 + rand() * 2.9 * t;
                marks.move_to(x - w * 0.5, y);
                marks.line_to(x + w * 0.28, y - h * 0.65);
                marks.line_to(x + w * 0.5, y);
                marks.line_to(x - w * 0.35, y + h);
                marks.close();
            }
            if let Some(path) = marks.finish() {
                self.paint(&path, Shader::SolidColor(color(ink)));
            }
        }
    }
}
