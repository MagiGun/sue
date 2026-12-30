//! Text drawn into pixels: lines laid out across, or in columns down and
//! right to left as manga balloons read, in an installed font, each glyph's
//! outline filled with anti-aliased coverage. Studios that put text in
//! pictures (a paint studio's text layers, titles over video) draw it here.
//!
//! The filling is the accumulation rasterizer that Sue's icons use too:
//! [`sue_wm::icons::raster::fill`].

mod faces;

use faces::{Files, Letter};
use std::ops::Range;

use sue_model::CharFormat;
use sue_wm::icons::raster::fill;
use ttf_parser::{Face, OutlineBuilder};

/// Text to draw.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TextSpec<'a> {
    /// The words, lines apart by `\n`.
    pub text: &'a str,
    /// The font family (empty: Sue's own).
    pub font: &'a str,
    /// Size in pixels (the em).
    pub size: f32,
    /// The ink, sRGB.
    pub rgb: [u8; 3],
    /// Where it starts: the top left corner (top right for columns), or
    /// its middle when `center` is set.
    pub at: [f32; 2],
    /// Centered on `at`, every line centered too.
    pub center: bool,
    /// In columns, top to bottom and right to left.
    pub vertical: bool,
    /// Extra room between letters, in ems (0 for the font's own).
    pub tracking: f32,
    /// Line spacing, times the font's own (0 or 1 for the font's own).
    pub leading: f32,
    /// How the lines line up with each other.
    pub justify: Justify,
    /// A curve the words follow, their baseline on it (empty: straight).
    /// Lines after the first follow it further down.
    pub path: &'a [[f32; 2]],
    /// Readings (ruby, furigana) set small over the words they read (to
    /// their right in columns). Not drawn on a curve.
    pub ruby: &'a [Ruby],
    /// Bold, italic, underline and strike through.
    pub style: TextStyle,
}

/// How words are set: heavier, slanted, with a line under or through
/// them. A family with a bold or italic face of its own draws with it;
/// else the letters are made heavier or slanted (Sue's own font has one
/// face).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct TextStyle {
    /// Heavier letters.
    pub bold: bool,
    /// Slanted letters.
    pub italic: bool,
    /// A line under the words (beside them in columns).
    pub underline: bool,
    /// A line through the words.
    pub strike: bool,
}

/// How far a made italic leans: across per unit up.
const SLANT: f32 = 0.21;
/// How much heavier a made bold is, in ems.
const EMBOLDEN: f32 = 0.045;

/// A reading set over some of the words: the characters it covers
/// (counted as [`CaretSlot`]s count them) and what it says.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Ruby {
    /// The characters it reads.
    pub range: std::ops::Range<usize>,
    /// The reading.
    pub text: String,
}

/// Ruby is half the size of the words it reads.
const RUBY_SCALE: f32 = 0.5;

/// Edges of a glyph in pixels, as lines.
struct Outline {
    lines: Vec<[[f32; 2]; 2]>,
    start: [f32; 2],
    last: [f32; 2],
    origin: [f32; 2],
    scale: f32,
    /// The glyph's turn: the cosine and sine of its angle.
    turn: [f32; 2],
    /// How far it leans: across per unit up (0 upright).
    slant: f32,
}

impl Outline {
    fn point(&self, x: f32, y: f32) -> [f32; 2] {
        let (lx, ly) = ((x + y * self.slant) * self.scale, -y * self.scale);
        let [c, s] = self.turn;
        [
            self.origin[0] + lx * c - ly * s,
            self.origin[1] + lx * s + ly * c,
        ]
    }

    fn line(&mut self, to: [f32; 2]) {
        self.lines.push([self.last, to]);
        self.last = to;
    }
}

impl OutlineBuilder for Outline {
    fn move_to(&mut self, x: f32, y: f32) {
        let p = self.point(x, y);
        self.start = p;
        self.last = p;
    }

    fn line_to(&mut self, x: f32, y: f32) {
        let p = self.point(x, y);
        self.line(p);
    }

    fn quad_to(&mut self, x1: f32, y1: f32, x: f32, y: f32) {
        let (from, control, to) = (self.last, self.point(x1, y1), self.point(x, y));
        for step in 1..=8 {
            let t = step as f32 / 8.0;
            let u = 1.0 - t;
            self.line([
                u * u * from[0] + 2.0 * u * t * control[0] + t * t * to[0],
                u * u * from[1] + 2.0 * u * t * control[1] + t * t * to[1],
            ]);
        }
    }

    fn curve_to(&mut self, x1: f32, y1: f32, x2: f32, y2: f32, x: f32, y: f32) {
        let (from, c1, c2, to) = (
            self.last,
            self.point(x1, y1),
            self.point(x2, y2),
            self.point(x, y),
        );
        for step in 1..=12 {
            let t = step as f32 / 12.0;
            let u = 1.0 - t;
            let (a, b, c, d) = (u * u * u, 3.0 * u * u * t, 3.0 * u * t * t, t * t * t);
            self.line([
                a * from[0] + b * c1[0] + c * c2[0] + d * to[0],
                a * from[1] + b * c1[1] + c * c2[1] + d * to[1],
            ]);
        }
    }

    fn close(&mut self) {
        if self.last != self.start {
            let start = self.start;
            self.line(start);
        }
    }
}

/// Lays `coverage` of a `w` by `h` box at `min` over the pixels in `rgb`.
fn blend(
    pixels: &mut [u8],
    width: u32,
    height: u32,
    coverage: &[f32],
    min: [i64; 2],
    w: usize,
    rgb: [u8; 3],
) {
    for (index, cover) in coverage.iter().enumerate() {
        if *cover <= 0.0 {
            continue;
        }
        let (x, y) = (min[0] + (index % w) as i64, min[1] + (index / w) as i64);
        if x < 0 || y < 0 || x >= i64::from(width) || y >= i64::from(height) {
            continue;
        }
        let at = ((y as u32 * width + x as u32) * 4) as usize;
        let under = f32::from(pixels[at + 3]) / 255.0;
        let alpha = cover + under * (1.0 - cover);
        for channel in 0..3 {
            let mixed = f32::from(rgb[channel]) * cover
                + f32::from(pixels[at + channel]) * under * (1.0 - cover);
            pixels[at + channel] = (mixed / alpha.max(1e-6)).round().clamp(0.0, 255.0) as u8;
        }
        pixels[at + 3] = (alpha * 255.0).round() as u8;
    }
}

/// Draws one glyph with its origin (on the baseline) at `origin`; returns
/// its box.
#[allow(
    clippy::too_many_arguments,
    reason = "a glyph, where, and the pixels it lands on"
)]
fn glyph(
    face: &Face<'_>,
    id: ttf_parser::GlyphId,
    (origin, turn): ([f32; 2], [f32; 2]),
    scale: f32,
    slant: f32,
    pixels: &mut [u8],
    width: u32,
    height: u32,
    rgb: [u8; 3],
) -> Option<[f32; 4]> {
    let mut outline = Outline {
        lines: Vec::new(),
        start: origin,
        last: origin,
        origin,
        scale,
        turn,
        slant,
    };
    face.outline_glyph(id, &mut outline)?;
    let (mut x0, mut y0, mut x1, mut y1) = (f32::MAX, f32::MAX, f32::MIN, f32::MIN);
    for point in outline.lines.iter().flatten() {
        (x0, y0, x1, y1) = (
            x0.min(point[0]),
            y0.min(point[1]),
            x1.max(point[0]),
            y1.max(point[1]),
        );
    }
    if x1 <= x0 || y1 <= y0 {
        return None;
    }
    if width == 0 || height == 0 {
        return Some([x0, y0, x1, y1]);
    }
    let min = [x0.floor() - 1.0, y0.floor() - 1.0];
    let (w, h) = (
        (x1.ceil() - min[0] + 2.0) as usize,
        (y1.ceil() - min[1] + 2.0) as usize,
    );
    let coverage = fill(&outline.lines, min, w, h);
    blend(
        pixels,
        width,
        height,
        &coverage,
        [min[0] as i64, min[1] as i64],
        w,
        rgb,
    );
    Some([x0, y0, x1, y1])
}

/// How lines line up with each other: their starts, middles or ends
/// (tops, middles or bottoms in columns).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Justify {
    /// Lines start together (left, or top in columns).
    #[default]
    Start,
    /// Lines are centered on each other.
    Middle,
    /// Lines end together (right, or bottom in columns).
    End,
}

/// One line laid out: each glyph's origin on the baseline and its turn
/// (cosine and sine), and the caret places before each character and
/// after the last (`[top, bottom]`).
struct LaidLine {
    glyphs: Vec<(Letter, [f32; 2], [f32; 2])>,
    slots: Vec<[[f32; 2]; 2]>,
}

/// Track only between visible positions. A variation selector has a
/// caret index, but takes no room on either a line or a curve.
/// `tracking` is what a letter of the layer's own size gets.
fn spaced(line: &[Letter], tracking: f32) -> impl Iterator<Item = (Letter, f32)> {
    let last = line.iter().rposition(|ch| !ch.invisible).unwrap_or(0);
    line.iter().enumerate().map(move |(i, &ch)| {
        let extra = if !ch.invisible && i < last {
            tracking * ch.scale
        } else {
            0.0
        };
        (ch, ch.advance + extra)
    })
}

/// Where along `path` arc length `s` is, and which way the path goes
/// there; before its start and past its end it carries on straight.
fn along(path: &[[f32; 2]], lengths: &[f32], s: f32) -> ([f32; 2], [f32; 2]) {
    let last = path.len() - 1;
    let index = lengths
        .iter()
        .position(|length| *length >= s)
        .unwrap_or(last)
        .clamp(1, last);
    let (a, b) = (path[index - 1], path[index]);
    let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
    let length = dx.hypot(dy).max(1e-6);
    let tangent = [dx / length, dy / length];
    let t = s - lengths[index - 1];
    ([a[0] + tangent[0] * t, a[1] + tangent[1] * t], tangent)
}

/// [`lay_out`] along `spec.path`: each line's baseline on the curve (later
/// lines further down), each glyph turned with it.
fn lay_out_on_path(
    spec: &TextSpec<'_>,
    faces: &faces::Faces<'_>,
    lines: &[Vec<Letter>],
) -> Vec<LaidLine> {
    let path = spec.path;
    let leading = if spec.leading > 0.0 {
        spec.leading
    } else {
        1.0
    };
    let tracking = spec.tracking * spec.size;
    // Which way is down from the curve at each of its points.
    let normals: Vec<[f32; 2]> = (0..path.len())
        .map(|index| {
            let (a, b) = (
                path[index.saturating_sub(1)],
                path[(index + 1).min(path.len() - 1)],
            );
            let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
            let length = dx.hypot(dy).max(1e-6);
            [-dy / length, dx / length]
        })
        .collect();
    let mut below = 0.0;
    let mut above: Option<faces::Heights> = None;
    lines
        .iter()
        .map(|line| {
            // Each line follows its own curve, the first one moved down,
            // so lines inside a bend do not crowd.
            let heights = faces.heights(line);
            if let Some(above) = above.replace(heights) {
                below += above.line * leading - above.up + heights.up;
            }
            let curve: Vec<[f32; 2]> = path
                .iter()
                .zip(&normals)
                .map(|(p, n)| [p[0] + n[0] * below, p[1] + n[1] * below])
                .collect();
            let mut lengths = vec![0.0_f32];
            for pair in curve.windows(2) {
                let step = (pair[1][0] - pair[0][0]).hypot(pair[1][1] - pair[0][1]);
                lengths.push(lengths[lengths.len() - 1] + step);
            }
            let total = lengths[lengths.len() - 1];
            let wide: f32 = spaced(line, tracking).map(|(_, step)| step).sum();
            let mut s = match spec.justify {
                Justify::Start => 0.0,
                Justify::Middle => (total - wide) / 2.0,
                Justify::End => total - wide,
            };
            let slot = |s: f32| {
                let (base, tangent) = along(&curve, &lengths, s);
                let normal = [-tangent[1], tangent[0]];
                [
                    [
                        base[0] - normal[0] * heights.up,
                        base[1] - normal[1] * heights.up,
                    ],
                    [
                        base[0] - normal[0] * heights.down,
                        base[1] - normal[1] * heights.down,
                    ],
                ]
            };
            let mut laid = LaidLine {
                glyphs: Vec::new(),
                slots: Vec::new(),
            };
            for (ch, step) in spaced(line, tracking) {
                let advance = ch.advance;
                laid.slots.push(slot(s));
                // Turned about its middle, so it sits on the curve there.
                let (middle, tangent) = along(&curve, &lengths, s + advance / 2.0);
                laid.glyphs.push((
                    ch,
                    [
                        middle[0] - tangent[0] * advance / 2.0,
                        middle[1] - tangent[1] * advance / 2.0,
                    ],
                    tangent,
                ));
                s += step;
            }
            laid.slots.push(slot(s));
            laid
        })
        .collect()
}

/// The font and its sizes for `spec`.
struct Metrics<'a> {
    face: Face<'a>,
    scale: f32,
    ascender: f32,
    descender: f32,
    line_height: f32,
}

/// Lays `spec` out as [`draw_text`] draws it.
fn lay_out(spec: &TextSpec<'_>, faces: &faces::Faces<'_>, lines: &[Vec<Letter>]) -> Vec<LaidLine> {
    if spec.path.len() >= 2 && !spec.vertical {
        return lay_out_on_path(spec, faces, lines);
    }
    let leading = if spec.leading > 0.0 {
        spec.leading
    } else {
        1.0
    };
    let tracking = spec.tracking * spec.size;
    let mut out = Vec::with_capacity(lines.len());
    if spec.vertical {
        // Columns right to left, each character in an em square, a column
        // as wide as its largest letter needs.
        let em = |ch: &Letter| spec.size * ch.scale;
        let step = |ch: &Letter| em(ch) * 1.05 + tracking * ch.scale;
        let tall = |line: &[Letter]| {
            let steps = line.iter().filter(|ch| !ch.invisible).map(step);
            steps.sum::<f32>()
        };
        let longest = lines.iter().map(|line| tall(line)).fold(0.0, f32::max);
        let columns: Vec<f32> = lines
            .iter()
            .map(|line| {
                let largest = line.iter().filter(|ch| !ch.invisible).map(em);
                largest.reduce(f32::max).unwrap_or(spec.size) * 1.2 * leading
            })
            .collect();
        let (right, top) = if spec.center {
            (
                spec.at[0] + columns.iter().sum::<f32>() / 2.0,
                spec.at[1] - longest / 2.0,
            )
        } else {
            (spec.at[0], spec.at[1])
        };
        let mut edge = right;
        for (line, column) in lines.iter().zip(columns) {
            let middle = edge - column / 2.0;
            edge -= column;
            let start = top
                + match spec.justify {
                    Justify::Start => 0.0,
                    Justify::Middle => (longest - tall(line)) / 2.0,
                    Justify::End => longest - tall(line),
                };
            let mut laid = LaidLine {
                glyphs: Vec::new(),
                slots: Vec::new(),
            };
            let mut y = start;
            for &ch in line {
                laid.slots
                    .push([[middle + column * 0.45, y], [middle - column * 0.45, y]]);
                let font = faces.get(ch.family);
                let baseline =
                    y + (em(&ch) * 1.05 + (font.ascender + font.descender) * ch.scale) / 2.0;
                laid.glyphs
                    .push((ch, [middle - ch.advance / 2.0, baseline], [1.0, 0.0]));
                if !ch.invisible {
                    y += step(&ch);
                }
            }
            laid.slots
                .push([[middle + column * 0.45, y], [middle - column * 0.45, y]]);
            out.push(laid);
        }
    } else {
        let heights: Vec<_> = lines.iter().map(|line| faces.heights(line)).collect();
        let wide = |line: &[Letter]| spaced(line, tracking).map(|(_, step)| step).sum::<f32>();
        let widest = lines.iter().map(|line| wide(line)).fold(0.0, f32::max);
        let total = heights.iter().map(|line| line.line).sum::<f32>() * leading;
        let (left, top) = if spec.center {
            (spec.at[0] - widest / 2.0, spec.at[1] - total / 2.0)
        } else {
            (spec.at[0], spec.at[1])
        };
        let mut y = top;
        for (line, heights) in lines.iter().zip(heights) {
            let line_height = heights.line * leading;
            let mut x = left
                + match spec.justify {
                    Justify::Start => 0.0,
                    Justify::Middle => (widest - wide(line)) / 2.0,
                    Justify::End => widest - wide(line),
                };
            let baseline = y + heights.up;
            let mut laid = LaidLine {
                glyphs: Vec::new(),
                slots: Vec::new(),
            };
            for (ch, step) in spaced(line, tracking) {
                laid.slots.push([[x, y], [x, y + line_height]]);
                laid.glyphs.push((ch, [x, baseline], [1.0, 0.0]));
                x += step;
            }
            laid.slots.push([[x, y], [x, y + line_height]]);
            y += line_height;
            out.push(laid);
        }
    }
    out
}

/// The underline (`under`) or the strike through of a laid line: a band
/// along each glyph, a twentieth of an em thick, as quadrilaterals. In
/// columns an underline runs down the right of the column and a strike
/// down its middle. Only the letters that carry it get one, in their own
/// color.
fn rule(spec: &TextSpec<'_>, line: &LaidLine, under: bool) -> Vec<Band> {
    joined(glyph_rules(spec, line, under))
}

/// Four corners and the color to fill them with.
type Band = ([[f32; 2]; 4], [u8; 3]);

/// `bands` with each one that carries straight on from the one before
/// (its start edge is the last one's end edge, the same way along) made
/// one with it: a rule drawn in pieces shows faint seams where the
/// pieces' soft edges meet.
fn joined(bands: Vec<Band>) -> Vec<Band> {
    let same = |a: [f32; 2], b: [f32; 2]| (a[0] - b[0]).abs() < 0.01 && (a[1] - b[1]).abs() < 0.01;
    let along = |band: &[[f32; 2]; 4]| {
        let d = [band[1][0] - band[0][0], band[1][1] - band[0][1]];
        let length = d[0].hypot(d[1]);
        (length > 0.0).then(|| [d[0] / length, d[1] / length])
    };
    let mut out: Vec<Band> = Vec::with_capacity(bands.len());
    for (band, rgb) in bands {
        if let Some((last, color)) = out.last_mut()
            && *color == rgb
            && same(last[1], band[0])
            && same(last[2], band[3])
            && let (Some(a), Some(b)) = (along(last), along(&band))
            && (a[0] * b[1] - a[1] * b[0]).abs() < 1e-3
            && a[0] * b[0] + a[1] * b[1] > 0.0
        {
            last[1] = band[1];
            last[2] = band[2];
            continue;
        }
        out.push((band, rgb));
    }
    out
}

/// The rule of [`rule`] as a band along each glyph.
fn glyph_rules(spec: &TextSpec<'_>, line: &LaidLine, under: bool) -> Vec<Band> {
    let glyphs = &line.glyphs;
    let ruled = |ch: &Letter| if under { ch.underline } else { ch.strike };
    // An underline runs level under words of several sizes, at the depth
    // the largest needs; a strike goes through the middle of each size.
    let mut sizes = vec![0.0_f32; glyphs.len()];
    let mut at = 0;
    while at < glyphs.len() {
        let first = glyphs[at].0.scale;
        let together = glyphs[at..]
            .iter()
            .take_while(|(ch, ..)| ruled(ch) && (under || ch.scale == first))
            .count();
        let scale = glyphs[at..at + together].iter().map(|(ch, ..)| ch.scale);
        let size = scale.fold(0.0, f32::max) * spec.size;
        sizes[at..at + together].fill(size);
        at += together.max(1);
    }
    let half = |size: f32| (size / 20.0).max(1.0) / 2.0;
    if spec.vertical {
        // Slots run [right, left] at each character's top.
        return line
            .slots
            .windows(2)
            .zip(glyphs.iter().zip(&sizes))
            .filter(|(_, ((ch, ..), _))| ruled(ch))
            .map(|(pair, ((ch, ..), size))| {
                let [[right, top], [left, _]] = pair[0];
                let bottom = pair[1][0][1];
                let half = half(*size);
                let x = if under { right } else { (right + left) / 2.0 };
                // From the top edge (first and last corners) to the
                // bottom one (second and third), as the bands across go.
                let band = [
                    [x - half, top],
                    [x - half, bottom],
                    [x + half, bottom],
                    [x + half, top],
                ];
                (band, ch.rgb)
            })
            .collect();
    }
    glyphs
        .iter()
        .enumerate()
        .filter(|(_, (ch, ..))| ruled(ch))
        .map(|(index, &(ch, origin, turn))| {
            let size = sizes[index];
            let half = half(size);
            // Below the baseline by a tenth of an em, or through the
            // middle of the small letters (about a quarter em up).
            let drop = if under { size * 0.1 } else { -size * 0.27 };
            let advance = ch.advance;
            // To the next glyph when it follows on, so tracking leaves no
            // gap in the line.
            let end = glyphs
                .get(index + 1)
                .filter(|(next, ..)| ruled(next))
                .map(|next| next.1)
                .filter(|next| {
                    let along = (next[0] - origin[0]) * turn[0] + (next[1] - origin[1]) * turn[1];
                    along > 0.0 && along < advance * 2.0 + size
                })
                .unwrap_or([origin[0] + turn[0] * advance, origin[1] + turn[1] * advance]);
            // Down from the baseline is the turn's normal.
            let normal = [-turn[1], turn[0]];
            let at = |p: [f32; 2], off: f32| [p[0] + normal[0] * off, p[1] + normal[1] * off];
            let band = [
                at(origin, drop - half),
                at(end, drop - half),
                at(end, drop + half),
                at(origin, drop + half),
            ];
            (band, ch.rgb)
        })
        .collect()
}

/// Fills the quadrilateral `band` in `rgb`; the box it covers.
fn fill_band(
    band: [[f32; 2]; 4],
    pixels: &mut [u8],
    width: u32,
    height: u32,
    rgb: [u8; 3],
) -> Option<[f32; 4]> {
    let lines: Vec<[[f32; 2]; 2]> = (0..4).map(|i| [band[i], band[(i + 1) % 4]]).collect();
    let (mut x0, mut y0, mut x1, mut y1) = (f32::MAX, f32::MAX, f32::MIN, f32::MIN);
    for p in band {
        (x0, y0, x1, y1) = (x0.min(p[0]), y0.min(p[1]), x1.max(p[0]), y1.max(p[1]));
    }
    if x1 <= x0 || y1 <= y0 {
        return None;
    }
    if width == 0 || height == 0 {
        return Some([x0, y0, x1, y1]);
    }
    let min = [x0.floor() - 1.0, y0.floor() - 1.0];
    let (w, h) = (
        (x1.ceil() - min[0] + 2.0) as usize,
        (y1.ceil() - min[1] + 2.0) as usize,
    );
    let coverage = fill(&lines, min, w, h);
    blend(
        pixels,
        width,
        height,
        &coverage,
        [min[0] as i64, min[1] as i64],
        w,
        rgb,
    );
    Some([x0, y0, x1, y1])
}

/// The same outlines as the renderer, before clipping them to the page.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct TextMeasure {
    /// Ink boundaries, including readings and rules, or none for no ink.
    pub bounds: Option<[f32; 4]>,
    /// Visible characters missing even after checking fallback faces.
    pub missing: usize,
}

/// Measures text without allocating a page or filling the outlines.
#[must_use]
pub fn measure_text(spec: &TextSpec<'_>) -> TextMeasure {
    measure_runs(spec, &[])
}

/// Measure the same inline emphasis and ink as [`draw_runs`].
#[must_use]
pub fn measure_runs(spec: &TextSpec<'_>, runs: &[(Range<usize>, CharFormat)]) -> TextMeasure {
    let mut missing = 0;
    let bounds = paint(&mut [], 0, 0, spec, runs, &mut missing);
    TextMeasure { bounds, missing }
}

/// Draws `spec` over `pixels` (RGBA8, `width` by `height`). Returns the box
/// the text covers, `[x0, y0, x1, y1]`, or `None` when nothing drew (no
/// font, no glyphs).
pub fn draw_text(
    pixels: &mut [u8],
    width: u32,
    height: u32,
    spec: &TextSpec<'_>,
) -> Option<[f32; 4]> {
    draw_runs(pixels, width, height, spec, &[])
}

/// Like [`draw_text`], with the style, color, font and size of each run
/// its own. The runs are ordered, disjoint UTF-8 byte ranges of
/// `spec.text`. A size is a multiple of `spec.size` ([`CharFormat`]'s
/// `scale`; its `size`, in points, means nothing on a picture). They share
/// one baseline, and a line makes room for its largest letters.
pub fn draw_runs(
    pixels: &mut [u8],
    width: u32,
    height: u32,
    spec: &TextSpec<'_>,
    runs: &[(Range<usize>, CharFormat)],
) -> Option<[f32; 4]> {
    paint(pixels, width, height, spec, runs, &mut 0)
}

/// An empty destination computes just the bounds and missing characters.
fn paint(
    pixels: &mut [u8],
    width: u32,
    height: u32,
    spec: &TextSpec<'_>,
    runs: &[(Range<usize>, CharFormat)],
    missing: &mut usize,
) -> Option<[f32; 4]> {
    let files = Files::load(spec, runs)?;
    let faces = files.parse(spec.size)?;
    let mut covered: Option<[f32; 4]> = None;
    let laid = lay_out(spec, &faces, &faces.lines(spec, runs));

    let mut grow = |[a, b, c, d]: [f32; 4]| {
        covered = Some(covered.map_or([a, b, c, d], |[x0, y0, x1, y1]| {
            [x0.min(a), y0.min(b), x1.max(c), y1.max(d)]
        }));
    };
    // A made bold is the glyph drawn again all around where it sits, so
    // its strokes grow alike whichever way they run, with round corners.
    const AROUND: [[f32; 2]; 8] = [
        [0.6, 0.0],
        [0.42, 0.42],
        [0.0, 0.6],
        [-0.42, 0.42],
        [-0.6, 0.0],
        [-0.42, -0.42],
        [0.0, -0.6],
        [0.42, -0.42],
    ];
    for line in &laid {
        for &(letter, origin, turn) in &line.glyphs {
            *missing += usize::from(letter.missing);
            let Some(id) = letter.id else {
                continue;
            };
            let font = faces.get(letter.face);
            let heavier = spec.size * letter.scale * EMBOLDEN;
            let slant = if letter.italic { SLANT } else { 0.0 };
            let passes: &[[f32; 2]] = if letter.bold { &AROUND } else { &[[0.0, 0.0]] };
            for &[ahead, up] in passes {
                // Up from the baseline is against the turn's normal.
                let at = [
                    origin[0] + (turn[0] * ahead + turn[1] * up) * heavier,
                    origin[1] + (turn[1] * ahead - turn[0] * up) * heavier,
                ];
                if let Some(drawn) = glyph(
                    &font.face,
                    id,
                    (at, turn),
                    font.scale * letter.scale,
                    slant,
                    pixels,
                    width,
                    height,
                    letter.rgb,
                ) {
                    grow(drawn);
                }
            }
        }
        for under in [true, false] {
            for (band, rgb) in rule(spec, line, under) {
                if let Some(drawn) = fill_band(band, pixels, width, height, rgb) {
                    grow(drawn);
                }
            }
        }
    }
    if spec.path.len() < 2 && !spec.ruby.is_empty() {
        let slots: Vec<_> = laid
            .iter()
            .flat_map(|line| line.slots.iter().copied())
            .collect();
        for ruby in spec.ruby {
            let Some(at) = ruby_at(spec, &slots, ruby, &faces) else {
                continue;
            };
            let small = TextSpec {
                text: &ruby.text,
                size: spec.size * RUBY_SCALE,
                at,
                center: false,
                tracking: 0.0,
                leading: 0.0,
                justify: Justify::Start,
                path: &[],
                ruby: &[],
                style: TextStyle {
                    underline: false,
                    strike: false,
                    ..spec.style
                },
                ..*spec
            };
            if let Some([a, b, c, d]) = paint(pixels, width, height, &small, &[], missing) {
                covered = Some(covered.map_or([a, b, c, d], |[x0, y0, x1, y1]| {
                    [x0.min(a), y0.min(b), x1.max(c), y1.max(d)]
                }));
            }
        }
    }
    covered
}

/// Where `ruby`'s small text starts (its top left, top right in columns):
/// centered over the characters it reads, just above their line (to the
/// right of their column). `None` when its characters are not there or
/// span lines.
fn ruby_at(
    spec: &TextSpec<'_>,
    slots: &[[[f32; 2]; 2]],
    ruby: &Ruby,
    faces: &faces::Faces<'_>,
) -> Option<[f32; 2]> {
    if ruby.range.start >= ruby.range.end || ruby.text.is_empty() {
        return None;
    }
    let [start_top, _] = *slots.get(ruby.range.start)?;
    let [end_top, _] = *slots.get(ruby.range.end)?;
    let size = spec.size * RUBY_SCALE;
    let letters = ruby.text.chars().map(|ch| faces.letter(spec, ch, None));
    if spec.vertical {
        // The same column: the caret's right end keeps its x.
        if (start_top[0] - end_top[0]).abs() > 0.5 {
            return None;
        }
        let tall = letters.filter(|ch| !ch.invisible).count() as f32 * size * 1.05;
        let middle = (start_top[1] + end_top[1]) / 2.0;
        Some([start_top[0] + size * 1.2, middle - tall / 2.0])
    } else {
        // The same line: the caret's top keeps its y.
        if (start_top[1] - end_top[1]).abs() > 0.5 {
            return None;
        }
        let wide = letters.map(|ch| ch.advance * RUBY_SCALE).sum::<f32>();
        let middle = (start_top[0] + end_top[0]) / 2.0;
        let line_height = faces.primary().line_height * RUBY_SCALE;
        Some([middle - wide / 2.0, start_top[1] - line_height * 0.8])
    }
}

/// The sizes of `face` at `size` pixels to the em.
fn metrics(face: Face<'_>, size: f32) -> Metrics<'_> {
    let scale = size / f32::from(face.units_per_em().max(1));
    let ascender = f32::from(face.ascender()) * scale;
    let descender = f32::from(face.descender()) * scale;
    let line_height = (ascender - descender + f32::from(face.line_gap()) * scale).max(size);
    Metrics {
        face,
        scale,
        ascender,
        descender,
        line_height,
    }
}

/// Where a caret stands before the character at `index` (counted in
/// characters, line breaks too; the last one is after the end): a line
/// from `top` to `bottom`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CaretSlot {
    /// The character it stands before.
    pub index: usize,
    /// The caret's top end (its right end in columns).
    pub top: [f32; 2],
    /// The caret's bottom end (its left end in columns).
    pub bottom: [f32; 2],
}

/// Every place a caret can stand in `spec`, laid out as [`draw_text`]
/// draws it, in order. Empty when no font loads.
#[must_use]
pub fn caret_slots(spec: &TextSpec<'_>) -> Vec<CaretSlot> {
    caret_slots_runs(spec, &[])
}

/// The caret places for the same inline formatting as [`draw_runs`].
#[must_use]
pub fn caret_slots_runs(
    spec: &TextSpec<'_>,
    runs: &[(Range<usize>, CharFormat)],
) -> Vec<CaretSlot> {
    let Some(files) = Files::load(spec, runs) else {
        return Vec::new();
    };
    let Some(faces) = files.parse(spec.size) else {
        return Vec::new();
    };
    lay_out(spec, &faces, &faces.lines(spec, runs))
        .into_iter()
        .flat_map(|line| line.slots)
        .enumerate()
        .map(|(index, [top, bottom])| CaretSlot { index, top, bottom })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn spec(text: &str, vertical: bool) -> TextSpec<'_> {
        TextSpec {
            text,
            font: "",
            size: 32.0,
            rgb: [0, 0, 0],
            at: [10.0, 10.0],
            center: false,
            vertical,
            tracking: 0.0,
            leading: 0.0,
            justify: Justify::Start,
            path: &[],
            ruby: &[],
            style: TextStyle::default(),
        }
    }

    #[test]
    fn inline_ink_and_emphasis_follow_utf8_ranges_across_lines() {
        let text = spec("éHi\nHi", false);
        let mut plain = vec![0; 120 * 120 * 4];
        let mut mixed = plain.clone();
        let runs = [(
            5..7,
            CharFormat {
                bold: true,
                italic: true,
                color: Some([255, 0, 0]),
                ..Default::default()
            },
        )];
        draw_text(&mut plain, 120, 120, &text);
        let bounds = draw_runs(&mut mixed, 120, 120, &text, &runs);
        assert_eq!(bounds, measure_runs(&text, &runs).bounds);
        let second = caret_slots(&text)[4].top[1] as usize * 120 * 4;
        assert_eq!(mixed[..second], plain[..second]);
        let alpha = |pixels: &[u8]| {
            pixels[second..]
                .as_chunks::<4>()
                .0
                .iter()
                .map(|p| u32::from(p[3]))
                .sum::<u32>()
        };
        assert!(alpha(&mixed) > alpha(&plain));
        assert!(
            mixed[second..]
                .as_chunks::<4>()
                .0
                .iter()
                .filter(|p| p[3] > 0)
                .all(|p| p[0] == 255)
        );
    }

    #[test]
    fn each_run_has_its_own_font_and_size_on_one_baseline() {
        let mut plain = spec("ab\ncd", false);
        plain.size = 40.0;
        let of = |scale: Option<f32>, font: Option<&str>| CharFormat {
            scale,
            font: font.map(str::to_owned),
            ..CharFormat::default()
        };
        let even = caret_slots(&plain);
        let line = even[3].top[1] - even[0].top[1];
        // Twice as large, "b" is twice as wide, and its line twice as tall.
        let big = [(1..2, of(Some(2.0), None))];
        let slots = caret_slots_runs(&plain, &big);
        let wide = |slots: &[CaretSlot], i: usize| slots[i + 1].top[0] - slots[i].top[0];
        assert!((wide(&slots, 0) - wide(&even, 0)).abs() < 0.01);
        assert!((wide(&slots, 1) - 2.0 * wide(&even, 1)).abs() < 0.01);
        assert!((slots[3].top[1] - slots[0].top[1] - 2.0 * line).abs() < 0.01);
        assert_eq!(slots[0].top[1], slots[1].top[1], "one line, one top");
        // Its letters stand on the baseline of the small ones: an "x" and
        // an "x" of double size end at the same height.
        plain.text = "xx";
        let bottom =
            |runs: &[(Range<usize>, CharFormat)]| measure_runs(&plain, runs).bounds.unwrap()[3];
        let small = [(0..1, of(None, None)), (1..2, of(Some(0.5), None))];
        assert!((bottom(&small) - bottom(&[])).abs() < 1.0);
        // Another family has its own widths; one that is not installed is
        // lettered as the rest.
        plain.text = "ii";
        let own = caret_slots(&plain);
        let hack = caret_slots_runs(&plain, &[(1..2, of(None, Some("Hack")))]);
        assert_eq!(wide(&hack, 0), wide(&own, 0));
        assert!(wide(&hack, 1) > wide(&own, 1) * 1.5);
        let gone = caret_slots_runs(&plain, &[(1..2, of(None, Some("No Such Family 1")))]);
        assert_eq!(wide(&gone, 1), wide(&own, 1));
        // In columns the larger one takes the longer step and the wider
        // column.
        plain.text = "ab\nc";
        plain.vertical = true;
        let even = caret_slots(&plain);
        let slots = caret_slots_runs(&plain, &big);
        let down = |slots: &[CaretSlot], i: usize| slots[i + 1].top[1] - slots[i].top[1];
        assert!((down(&slots, 1) - 2.0 * down(&even, 1)).abs() < 0.01);
        assert!(slots[3].top[0] < even[3].top[0] - 20.0);
    }

    #[test]
    fn a_rule_runs_only_under_the_words_that_have_it() {
        let plain = spec("ab cd", false);
        let slots = caret_slots(&plain);
        let runs = [(
            3..5,
            CharFormat {
                underline: true,
                color: Some([200, 0, 0]),
                ..CharFormat::default()
            },
        )];
        let mut pixels = vec![0; 160 * 60 * 4];
        draw_runs(&mut pixels, 160, 60, &plain, &runs);
        let mut without = vec![0; 160 * 60 * 4];
        draw_text(&mut without, 160, 60, &plain);
        let row = |pixels: &[u8], x: f32| {
            let x = x as usize;
            let deep = slots[0].bottom[1] as usize;
            (30..deep).any(|y| pixels[(y * 160 + x) * 4 + 3] > 200)
        };
        // Under the middle of "c" there is a red rule, under "a" none.
        let middle = |i: usize| (slots[i].top[0] + slots[i + 1].top[0]) / 2.0;
        assert!(row(&pixels, slots[3].top[0] + 1.0) && !row(&without, slots[3].top[0] + 1.0));
        assert_eq!(row(&pixels, middle(2)), row(&without, middle(2)));
    }

    #[test]
    fn fallback_glyphs_have_ink_and_missing_characters_still_warn() {
        let face = spec("\u{1f600}", false);
        let measured = measure_text(&face);
        assert_eq!(measured.missing, 0);
        let mut pixels = vec![0; 80 * 80 * 4];
        assert_eq!(draw_text(&mut pixels, 80, 80, &face), measured.bounds);
        assert!(pixels.as_chunks::<4>().0.iter().any(|p| p[3] != 0));
        let slots = caret_slots(&face);
        assert!(slots[1].top[0] > slots[0].top[0] + face.size * 0.5);
        let unsupported = spec("\u{10ffff}", false);
        let review = measure_text(&unsupported);
        assert_eq!(review.missing, 1);
        assert!(review.bounds.is_some());
        assert!(inked(&unsupported).0 > 0);
        for vertical in [false, true] {
            let mut alternate = spec("\u{1f600}\u{fe0f}", vertical);
            alternate.tracking = 0.15;
            assert_eq!(measure_text(&alternate).missing, 0);
            let places = caret_slots(&alternate);
            assert_eq!(places[1].top, places[2].top);
        }
    }

    #[test]
    #[ignore = "requires installed Tahoma regular and bold and Segoe UI Emoji"]
    fn installed_tahoma_mixed_carets_and_emoji() {
        use sue_wm::fonts;
        for _ in 0..1000 {
            if fonts::ready() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        assert!(fonts::find("Tahoma").is_some_and(|f| f.has(true, false)));
        let mut caption = spec("REFLECTION", false);
        caption.font = "Tahoma";
        caption.size = 32.0 * 350.0 / 72.0;
        let regular = caret_slots(&caption);
        caption.style.bold = true;
        let bold = caret_slots(&caption);
        let width = bold[10].top[0] - bold[0].top[0];
        assert!((width - 998.0).abs() < 4.0, "bold advance {width}");
        assert!(bold[10].top[0] > regular[10].top[0] + 90.0);
        let runs = [(3..7, CharFormat::default())];
        let mixed = caret_slots_runs(&caption, &runs);
        for i in 0..10 {
            let expected = if (3..7).contains(&i) { &regular } else { &bold };
            let advance = |slots: &[CaretSlot]| slots[i + 1].top[0] - slots[i].top[0];
            assert!((advance(&mixed) - advance(expected)).abs() < 0.01);
        }
        let mut smile = spec("\u{1f642}", false);
        smile.font = "Tahoma";
        assert_eq!(measure_text(&smile).missing, 0);
        assert!(inked(&smile).0 > 0);
    }

    #[test]
    fn japanese_words_are_lettered_in_any_font() {
        let words = "\u{30c9}\u{30ad}\u{ff01} \u{6f2b}\u{753b}";
        for font in ["", "Hack"] {
            let shout = TextSpec {
                font,
                ..spec(words, true)
            };
            assert_eq!(measure_text(&shout).missing, 0, "{font}");
            // Bold is bold here too.
            let ink = |bold: bool| {
                let mut shout = shout;
                shout.style.bold = bold;
                let mut pixels = vec![0; 200 * 200 * 4];
                draw_text(&mut pixels, 200, 200, &shout);
                pixels
                    .iter()
                    .skip(3)
                    .step_by(4)
                    .map(|a| u64::from(*a))
                    .sum::<u64>()
            };
            assert!(ink(true) > ink(false) * 11 / 10);
        }
    }

    #[test]
    fn measuring_keeps_the_rendered_bounds_and_finds_missing_glyphs() {
        let ruby = [Ruby {
            range: 0..2,
            text: "hi".to_owned(),
        }];
        let path = [[13.0, 20.0], [180.0, 84.0]];
        for (vertical, curved) in [(false, false), (true, false), (false, true)] {
            let mut text = spec("Hi\nthere", vertical);
            text.at = [40.0, 26.0];
            text.center = true;
            text.ruby = &ruby;
            text.style.bold = true;
            text.style.underline = true;
            if curved {
                text.path = &path;
            }
            let measured = measure_text(&text);
            assert!(measured.bounds.is_some());
            assert_eq!(measured.missing, 0);
            assert_eq!(measured.bounds, draw_text(&mut [0; 8 * 8 * 4], 8, 8, &text));
        }
        let missing = measure_text(&spec("A \u{10ffff} B", false));
        assert_eq!(missing.missing, 1);
        assert!(missing.bounds.is_some());
    }

    /// The ink a spec lays on a 400 by 120 page: its coverage, and the
    /// rows and columns that hold any.
    fn inked(spec: &TextSpec<'_>) -> (u64, Vec<u32>, Vec<u32>) {
        let (width, height) = (400, 120);
        let mut pixels = vec![0; (width * height * 4) as usize];
        draw_text(&mut pixels, width, height, spec);
        let mut rows = Vec::new();
        let mut columns = Vec::new();
        let mut total = 0;
        for y in 0..height {
            for x in 0..width {
                let alpha = pixels[((y * width + x) * 4 + 3) as usize];
                if alpha > 0 {
                    total += u64::from(alpha);
                    rows.push(y);
                    columns.push(x);
                }
            }
        }
        rows.sort_unstable();
        rows.dedup();
        columns.sort_unstable();
        columns.dedup();
        (total, rows, columns)
    }

    #[test]
    fn styles_make_words_heavier_slanted_underlined_and_struck() {
        let plain = spec("Hello", false);
        let (ink, rows, _) = inked(&plain);
        assert!(ink > 0);
        let styled = |style: TextStyle| TextSpec { style, ..plain };
        // Bold: more ink.
        let (bold, bold_rows, _) = inked(&styled(TextStyle {
            bold: true,
            ..TextStyle::default()
        }));
        assert!(bold > ink * 11 / 10, "heavier: {bold} against {ink}");
        // Grown by a few pixels at most, up as well as across.
        let (top, bold_top) = (*rows.first().unwrap(), *bold_rows.first().unwrap());
        assert!(bold_top <= top && top - bold_top <= 2, "{bold_top} {top}");
        // Italic: the tops lean right, so the ink reaches further right.
        let (_, _, upright) = inked(&plain);
        let (_, _, leaning) = inked(&styled(TextStyle {
            italic: true,
            ..TextStyle::default()
        }));
        assert!(leaning.last() > upright.last(), "slanted");
        // Underline: ink below the lowest row the letters reach.
        let (_, under_rows, _) = inked(&styled(TextStyle {
            underline: true,
            ..TextStyle::default()
        }));
        assert!(under_rows.last() > rows.last(), "a line under the words");
        // Strike through: more ink, within the letters' rows.
        let (struck, struck_rows, _) = inked(&styled(TextStyle {
            strike: true,
            ..TextStyle::default()
        }));
        assert!(struck > ink, "a line through the words");
        assert_eq!(struck_rows.last(), rows.last());
        // Columns take them too.
        let column = spec("Hi", true);
        let (column_ink, _, _) = inked(&column);
        let (column_lined, _, _) = inked(&TextSpec {
            style: TextStyle {
                underline: true,
                ..TextStyle::default()
            },
            ..column
        });
        assert!(column_lined > column_ink);
    }

    #[test]
    fn an_underline_is_one_even_line_and_a_made_bold_thickens_bars_too() {
        // The underline's middle row is solid from end to end: no faint
        // seams where one letter's piece of it met the next one's.
        let (width, height) = (400_u32, 120_u32);
        let words = TextSpec {
            style: TextStyle {
                underline: true,
                ..TextStyle::default()
            },
            ..spec("Bold words", false)
        };
        let mut lined = vec![0; (width * height * 4) as usize];
        draw_text(&mut lined, width, height, &words);
        let mut plain = vec![0; (width * height * 4) as usize];
        draw_text(&mut plain, width, height, &spec("Bold words", false));
        let alpha = |pixels: &[u8], x: u32, y: u32| pixels[((y * width + x) * 4 + 3) as usize];
        // The row with the most ink the plain words do not have.
        let row = (0..height)
            .max_by_key(|&y| {
                (0..width)
                    .filter(|&x| alpha(&lined, x, y) > 0 && alpha(&plain, x, y) == 0)
                    .count()
            })
            .unwrap();
        let inked: Vec<u32> = (0..width).filter(|&x| alpha(&lined, x, row) > 0).collect();
        let (first, last) = (inked[0], *inked.last().unwrap());
        let even = alpha(&lined, (first + last) / 2, row);
        assert!(even > 100, "{even}");
        for x in first + 2..last - 1 {
            let at = alpha(&lined, x, row);
            assert!(
                at.abs_diff(even) <= 2,
                "a seam at {x} of {first}..{last}: {at} against {even}"
            );
        }
        // A made bold grows level strokes as well as upright ones: the
        // letters reach higher than plain ones. The top is measured to a
        // fraction of a pixel (the first inked row, less how full it is
        // at its fullest), as the growth is less than a pixel.
        let top = |pixels: &[u8]| {
            let y = (0..height)
                .find(|&y| (0..width).any(|x| alpha(pixels, x, y) > 0))
                .unwrap();
            let fullest = (0..width).map(|x| alpha(pixels, x, y)).max().unwrap();
            y as f32 + 1.0 - f32::from(fullest) / 255.0
        };
        // Hack comes without a bold.
        let hack = TextSpec {
            font: sue_wm::fonts::MONO,
            ..spec("Bold words", false)
        };
        plain.fill(0);
        draw_text(&mut plain, width, height, &hack);
        let mut bold = vec![0; (width * height * 4) as usize];
        draw_text(
            &mut bold,
            width,
            height,
            &TextSpec {
                style: TextStyle {
                    bold: true,
                    ..TextStyle::default()
                },
                ..hack
            },
        );
        assert!(top(&bold) < top(&plain), "{} {}", top(&bold), top(&plain));
    }

    #[test]
    fn ruby_sits_over_its_words_across_and_beside_them_in_columns() {
        let ruby = [Ruby {
            range: 0..2,
            text: "abc".to_owned(),
        }];
        for vertical in [false, true] {
            let words = TextSpec {
                at: [120.0, 60.0],
                ..spec("MMMM", vertical)
            };
            let (mut plain, mut read) = (vec![0u8; 240 * 240 * 4], vec![0u8; 240 * 240 * 4]);
            let Some(alone) = draw_text(&mut plain, 240, 240, &words) else {
                return;
            };
            let with = draw_text(
                &mut read,
                240,
                240,
                &TextSpec {
                    ruby: &ruby,
                    ..words
                },
            )
            .unwrap();
            if vertical {
                assert!(
                    with[2] > alone[2] + 4.0,
                    "beside the column: {alone:?} {with:?}"
                );
            } else {
                assert!(
                    with[1] < alone[1] - 4.0,
                    "over the line: {alone:?} {with:?}"
                );
            }
            // A reading over characters that are not there draws nothing.
            let mut none = vec![0u8; 240 * 240 * 4];
            let far = [Ruby {
                range: 10..12,
                text: "x".to_owned(),
            }];
            assert_eq!(
                draw_text(
                    &mut none,
                    240,
                    240,
                    &TextSpec {
                        ruby: &far,
                        ..words
                    }
                ),
                Some(alone)
            );
        }
    }

    #[test]
    fn text_fills_its_glyphs_smoothly_across_and_down() {
        let (width, height) = (200, 200);
        let mut pixels = vec![0; (width * height * 4) as usize];
        let [x0, y0, x1, y1] =
            draw_text(&mut pixels, width, height, &spec("Hello", false)).expect("drawn");
        assert!(x1 - x0 > y1 - y0, "a line is wider than tall");
        assert!(x0 >= 9.0 && y0 >= 10.0 && y1 < 60.0);
        let alphas: Vec<u8> = pixels
            .as_chunks::<4>()
            .0
            .iter()
            .map(|pixel| pixel[3])
            .collect();
        assert!(
            alphas.iter().filter(|alpha| **alpha == 255).count() > 100,
            "solid strokes"
        );
        assert!(
            alphas.iter().any(|alpha| (1..255).contains(alpha)),
            "smooth edges"
        );
        // The H's left stem is solid in its middle, and its middle is open above the bar.
        // Columns down: the same letters stand taller than wide.
        let mut column = vec![0; (width * height * 4) as usize];
        let [x0, y0, x1, y1] = draw_text(
            &mut column,
            width,
            height,
            &TextSpec {
                at: [190.0, 10.0],
                ..spec("Hey", true)
            },
        )
        .expect("drawn");
        assert!(y1 - y0 > x1 - x0);
        assert!(x1 <= 190.5, "from the right");
        // Centered text sits around its point.
        let mut centered = vec![0; (width * height * 4) as usize];
        let [x0, _, x1, _] = draw_text(
            &mut centered,
            width,
            height,
            &TextSpec {
                at: [100.0, 100.0],
                center: true,
                ..spec("Hi", false)
            },
        )
        .expect("drawn");
        assert!(((x0 + x1) / 2.0 - 100.0).abs() < 6.0);
    }

    #[test]
    fn carets_stand_between_the_letters_and_on_each_line() {
        let slots = caret_slots(&spec(
            "Hi
yo", false,
        ));
        // Three places on each line, the break counted once.
        assert_eq!(slots.len(), 6);
        assert_eq!(slots[0].top, [10.0, 10.0]);
        assert!(slots[1].top[0] > slots[0].top[0]);
        assert!(
            slots[3].top[1] > slots[0].top[1],
            "the second line is lower"
        );
        assert_eq!(slots[3].top[0], 10.0, "and starts at the left again");
        assert!(slots.iter().enumerate().all(|(n, slot)| slot.index == n));
        let down = caret_slots(&spec("ab", true));
        assert!(down[1].top[1] > down[0].top[1], "columns go down");
    }

    #[test]
    fn spacing_and_justification_move_letters_and_lines() {
        let plain = spec(
            "ab
abcd", false,
        );
        let slots = caret_slots(&plain);
        let wider = caret_slots(&TextSpec {
            tracking: 0.5,
            ..plain
        });
        // Letters further apart: "b" starts 16 pixels later.
        assert!((wider[1].top[0] - slots[1].top[0] - 16.0).abs() < 0.01);
        let taller = caret_slots(&TextSpec {
            leading: 2.0,
            ..plain
        });
        assert!(taller[3].top[1] - plain.at[1] > (slots[3].top[1] - plain.at[1]) * 1.9);
        // Ends together: the short line moves right, the long one stays.
        let right = caret_slots(&TextSpec {
            justify: Justify::End,
            ..plain
        });
        assert!(right[0].top[0] > slots[0].top[0]);
        assert_eq!(right[3].top[0], slots[3].top[0]);
        assert!(
            (right[2].top[0] - right[7].top[0]).abs() < 0.01,
            "the ends line up"
        );
        let mut pixels = vec![0; 200 * 200 * 4];
        assert!(
            draw_text(
                &mut pixels,
                200,
                200,
                &TextSpec {
                    tracking: 0.5,
                    ..plain
                }
            )
            .is_some()
        );
    }

    #[test]
    fn words_follow_a_curve_turned_with_it() {
        // Down the page: the words go down, so their carets lie across.
        let down = [[50.0, 10.0], [50.0, 190.0]];
        let on_path = TextSpec {
            path: &down,
            ..spec("Hey", false)
        };
        let slots = caret_slots(&on_path);
        assert_eq!(slots.len(), 4);
        assert!(slots[1].top[1] > slots[0].top[1], "along the path");
        assert!(
            (slots[1].top[0] - slots[1].bottom[0]).abs() > 20.0,
            "turned across it"
        );
        let mut pixels = vec![0; 200 * 200 * 4];
        let [x0, y0, x1, y1] = draw_text(&mut pixels, 200, 200, &on_path).expect("drawn");
        assert!(y1 - y0 > x1 - x0, "the line runs down the page");
        // An arc: the middle letter sits on the arc's top.
        let arc: Vec<[f32; 2]> = (0..=40)
            .map(|step| {
                let angle = std::f32::consts::PI * (1.0 + step as f32 / 40.0);
                [100.0 + 80.0 * angle.cos(), 150.0 + 80.0 * angle.sin()]
            })
            .collect();
        let centered = TextSpec {
            path: &arc,
            justify: Justify::Middle,
            ..spec("abc", false)
        };
        let middle = caret_slots(&centered)[1];
        assert!(middle.bottom[1] < 90.0, "up on the arc: {middle:?}");
    }
}
