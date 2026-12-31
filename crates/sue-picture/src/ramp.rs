//! Shading ramps: from one color, the run of colors a painter shades it
//! with, from the highlight to the deepest shadow.
//!
//! A shadow is not the same color made darker. Under warm light its hue
//! turns toward cool, under cool light toward warm, its chroma is fullest
//! in the half tone, and a highlight takes on the light's color. A
//! [`ShadingRamp`] works that out from its base color and a [`Look`] of
//! three values, in OKLCh (lightness, chroma and hue as people see them).
//! The base color itself is always on the ramp, exactly.
//!
//! Everything that shades from a color uses this one ramp: the Shading
//! Ramp palette, Shading Assist ([`crate::shading`]), the gradient map
//! that colors grays, and Sue's tools for models (`docs/local-mcp.md`).

use crate::gradient_map::{GradientMap, Stop};

/// Where the base color sits on a ramp, 0 (the deepest shadow) to 1 (the
/// highlight). The six named tones lie a fifth apart.
pub const BASE_AT: f32 = 0.6;

/// The most steps a ramp is cut into.
pub const MAX_STEPS: u8 = 8;

/// The widest turn of a shadow's hue, in degrees.
pub const MAX_TURN: f32 = 90.0;

/// The hue shadows turn to under warm light: a blue violet. The place
/// opposite it is a yellow green, so yellows go there through orange and
/// red, and greens through teal.
const COOL_SHADOW: f32 = 302.0;

/// The hue shadows turn to under cool light: a red orange.
const WARM_SHADOW: f32 = 45.0;

/// How far round from the hue opposite to where a shadow turns the turn
/// grows from none to all of it, in degrees.
const OPPOSITE: f32 = 12.0;

/// The hues of warm and of cool light.
const WARM_LIGHT: f32 = 90.0;
const COOL_LIGHT: f32 = 250.0;

/// What the light does to a color: three values that suit any base.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Look {
    /// The light, -1 (cool) to 1 (warm). At 0 it is neutral and no hue
    /// turns; from a quarter on, shadows turn by all of [`Self::turn`].
    pub light: f32,
    /// The most the deepest shadow's hue turns, in degrees.
    pub turn: f32,
    /// How deep the shadow goes and how strong the highlight is, 0 to 1.
    pub depth: f32,
}

impl Default for Look {
    fn default() -> Self {
        Start::Cloth.look()
    }
}

impl Look {
    /// `true` when every value is a number inside its limits.
    #[must_use]
    pub fn valid(self) -> bool {
        (-1.0..=1.0).contains(&self.light)
            && (0.0..=MAX_TURN).contains(&self.turn)
            && (0.0..=1.0).contains(&self.depth)
    }

    /// As text: the light, the turn and the depth, `/` between them.
    #[must_use]
    pub fn to_text(self) -> String {
        let Self { light, turn, depth } = self;
        format!("{light}/{turn}/{depth}")
    }

    /// Reads [`Self::to_text`]; `None` for anything else.
    #[must_use]
    pub fn from_text(text: &str) -> Option<Self> {
        let mut parts = text.split('/');
        let mut number = || parts.next()?.parse::<f32>().ok();
        let look = Self {
            light: number()?,
            turn: number()?,
            depth: number()?,
        };
        (parts.next().is_none() && look.valid()).then_some(look)
    }
}

/// The looks to start from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Start {
    Skin,
    Hair,
    Cloth,
    Metal,
    Leaves,
}

impl Start {
    /// Every one, in the order they are offered.
    pub const ALL: [Self; 5] = [
        Self::Skin,
        Self::Hair,
        Self::Cloth,
        Self::Metal,
        Self::Leaves,
    ];

    /// Its values.
    #[must_use]
    pub const fn look(self) -> Look {
        let (light, turn, depth) = match self {
            Self::Skin => (0.4, 30.0, 0.4),
            Self::Hair => (0.4, 45.0, 0.55),
            Self::Cloth => (0.5, 40.0, 0.5),
            // Hard contrast, a cool gleam and a hue that stays.
            Self::Metal => (-0.3, 15.0, 0.85),
            Self::Leaves => (0.7, 45.0, 0.6),
        };
        Look { light, turn, depth }
    }

    /// The word it is asked for by.
    #[must_use]
    pub const fn key(self) -> &'static str {
        match self {
            Self::Skin => "skin",
            Self::Hair => "hair",
            Self::Cloth => "cloth",
            Self::Metal => "metal",
            Self::Leaves => "leaves",
        }
    }

    /// The one of that word.
    #[must_use]
    pub fn from_key(key: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|start| start.key() == key)
    }

    /// The one `look` still is.
    #[must_use]
    pub fn of(look: Look) -> Option<Self> {
        Self::ALL.into_iter().find(|start| start.look() == look)
    }

    /// Its name.
    #[must_use]
    pub fn label(self) -> String {
        match self {
            Self::Skin => tr!("ramp-skin"),
            Self::Hair => tr!("ramp-hair"),
            Self::Cloth => tr!("ramp-cloth"),
            Self::Metal => tr!("ramp-metal"),
            Self::Leaves => tr!("ramp-leaves"),
        }
    }
}

/// One color's run from highlight to shadow.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ShadingRamp {
    /// The color it is worked out from, sRGB.
    pub base: [u8; 3],
    pub look: Look,
    /// 0 for a smooth run, or 2 to [`MAX_STEPS`] flat colors.
    pub steps: u8,
}

/// One color of a ramp, as a list of them shows it.
#[derive(Clone, Debug, PartialEq)]
pub struct Tone {
    /// What a painter calls it: Highlight, Light, Base and so on.
    pub name: String,
    /// Its place along the ramp, 0 to 1.
    pub at: f32,
    pub rgb: [u8; 3],
}

impl ShadingRamp {
    /// A smooth ramp of `base`.
    #[must_use]
    pub const fn new(base: [u8; 3], look: Look) -> Self {
        Self {
            base,
            look,
            steps: 0,
        }
    }

    /// The color at `at`, 0 (the deepest shadow) through [`BASE_AT`] (the
    /// base color) to 1 (the highlight), without steps.
    #[must_use]
    pub fn at(&self, at: f32) -> [u8; 3] {
        Run::new(self.base, self.look).at(at)
    }

    /// The color a surface lit by `at` shows: with steps, the step
    /// nearest to it.
    #[must_use]
    pub fn shown(&self, at: f32) -> [u8; 3] {
        if self.steps < 2 {
            return self.at(at);
        }
        let nearest = places(self.steps)
            .into_iter()
            .min_by(|a, b| (a - at).abs().total_cmp(&(b - at).abs()));
        self.at(nearest.unwrap_or(BASE_AT))
    }

    /// Its colors from light to dark with their names: the steps, or the
    /// six tones of a smooth ramp.
    #[must_use]
    pub fn tones(&self) -> Vec<Tone> {
        let steps = if self.steps < 2 { 6 } else { self.steps };
        let run = Run::new(self.base, self.look);
        let (up, down) = split(steps);
        places(steps)
            .into_iter()
            .enumerate()
            .map(|(index, at)| Tone {
                name: name(index, up, down),
                at,
                rgb: run.at(at),
            })
            .collect()
    }

    /// As a gradient map: brightness picks the color, so grays painted
    /// first take the ramp, a light gray of 60 % the base color.
    #[must_use]
    pub fn gradient_map(&self) -> GradientMap {
        let run = Run::new(self.base, self.look);
        let stops: Vec<Stop> = if self.steps < 2 {
            (0..=10_u8)
                .map(|tenth| {
                    let at = f32::from(tenth) / 10.0;
                    Stop::new(at, run.at(at))
                })
                .collect()
        } else {
            // Two stops a step, so each stays flat up to the next. Their
            // places are as fine as a gradient's text keeps them.
            let mut places = places(self.steps);
            places.reverse();
            let last = places.len() - 1;
            (0..=last)
                .flat_map(|index| {
                    let edge =
                        |a: usize, b: usize| ((places[a] + places[b]) * 5000.0).round() / 10_000.0;
                    let low = if index == 0 {
                        0.0
                    } else {
                        edge(index - 1, index)
                    };
                    let high = if index == last {
                        1.0
                    } else {
                        edge(index, index + 1)
                    };
                    let rgb = run.at(places[index]);
                    [Stop::new(low, rgb), Stop::new(high, rgb)]
                })
                .collect()
        };
        GradientMap::of(&stops).unwrap_or_default()
    }

    /// As text: the base as `rrggbb`, the look and the steps.
    #[must_use]
    pub fn to_text(&self) -> String {
        let [r, g, b] = self.base;
        format!(
            "{r:02x}{g:02x}{b:02x}/{}/{}",
            self.look.to_text(),
            self.steps
        )
    }

    /// Reads [`Self::to_text`]; `None` for anything else.
    #[must_use]
    pub fn from_text(text: &str) -> Option<Self> {
        let (base, rest) = text.split_once('/')?;
        let (look, steps) = rest.rsplit_once('/')?;
        let steps = steps.parse().ok()?;
        (steps != 1 && steps <= MAX_STEPS).then_some(())?;
        Some(Self {
            base: crate::color::parse_hex(base)?,
            look: Look::from_text(look)?,
            steps,
        })
    }
}

/// How many of `steps` colors are lighter and how many darker than the
/// base color.
const fn split(steps: u8) -> (u8, u8) {
    let up = steps * 2 / 5;
    (up, steps - 1 - up)
}

/// How far into the shadow step `step` of `steps` lies, 0 (the base) to 1
/// (the deepest). A shadow alone is not the deepest one.
#[must_use]
pub fn shadow_step(step: u8, steps: u8) -> f32 {
    if steps <= 1 {
        f32::from(step) * 2.0 / 3.0
    } else {
        f32::from(step) / f32::from(steps)
    }
}

/// Where the steps lie along the ramp, from light to dark.
fn places(steps: u8) -> Vec<f32> {
    let (up, down) = split(steps);
    let lights = (1..=up)
        .rev()
        .map(|step| BASE_AT + (1.0 - BASE_AT) * f32::from(step) / f32::from(up));
    let shadows = (1..=down).map(|step| BASE_AT * (1.0 - shadow_step(step, down)));
    lights
        .chain(std::iter::once(BASE_AT))
        .chain(shadows)
        .collect()
}

/// The name of color `index` of a ramp with `up` lighter and `down`
/// darker colors than its base.
fn name(index: usize, up: u8, down: u8) -> String {
    let (up, down) = (usize::from(up), usize::from(down));
    if index == up {
        return tr!("ramp-base");
    }
    if index < up {
        return match (index, up) {
            (0, _) => tr!("ramp-highlight"),
            (_, 2) => tr!("ramp-light-tone"),
            _ => tr!("ramp-light-number", number = index),
        };
    }
    match (index - up, down) {
        (1, 1 | 2) | (2, 3) => tr!("ramp-shadow"),
        (1, 3) => tr!("ramp-half-tone"),
        (2, 2) | (3, 3) => tr!("ramp-deep-shadow"),
        (step, _) => tr!("ramp-shadow-number", number = step),
    }
}

/// How the light falls on a ball seen from the front, lit from the upper
/// left: the place along a ramp at `(x, y)`, each -1 to 1 from its middle
/// with `y` going down. `None` beside the ball.
#[must_use]
pub fn ball(x: f32, y: f32) -> Option<f32> {
    const TO_LIGHT: [f32; 3] = [-0.5, -0.6, 0.6245];
    let away = x * x + y * y;
    if away > 1.0 {
        return None;
    }
    let facing = x * TO_LIGHT[0] + y * TO_LIGHT[1] + (1.0 - away).sqrt() * TO_LIGHT[2];
    let ease = |from: f32, to: f32| {
        let t = ((facing - from) / (to - from)).clamp(0.0, 1.0);
        t * t * (3.0 - 2.0 * t)
    };
    Some(BASE_AT * ease(-0.55, 0.75) + (1.0 - BASE_AT) * ease(0.75, 1.0))
}

/// A base color taken apart once, to read many places of its ramp.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Run {
    base: [u8; 3],
    look: Look,
    lightness: f32,
    chroma: f32,
    /// In degrees.
    hue: f32,
}

impl Run {
    pub(crate) fn new(base: [u8; 3], look: Look) -> Self {
        let [lightness, a, b] = lab_of(crate::color::unit(base).map(to_light));
        Self {
            base,
            look,
            lightness,
            chroma: a.hypot(b),
            hue: b.atan2(a).to_degrees(),
        }
    }

    /// See [`ShadingRamp::at`].
    pub(crate) fn at(&self, at: f32) -> [u8; 3] {
        let at = at.clamp(0.0, 1.0);
        if (at - BASE_AT).abs() < 1e-4 {
            return self.base;
        }
        crate::color::bytes(within(self.lab(at)).map(to_shown))
    }

    /// The color at `at` in OKLab, which a screen may not reach.
    fn lab(&self, at: f32) -> [f32; 3] {
        let Look { light, turn, depth } = self.look;
        let toward = |hue: f32| {
            let short = (hue - self.hue + 180.0).rem_euclid(360.0) - 180.0;
            // Colors just beside the opposite hue turn away from each
            // other, so they turn little: neighbors stay neighbors.
            let apart = ((180.0 - short.abs()) / OPPOSITE).min(1.0);
            short.clamp(-turn, turn) * apart
        };
        let (lightness, chroma, turned, tint, tint_hue) = if at < BASE_AT {
            let s = (BASE_AT - at) / BASE_AT;
            let hue = if light >= 0.0 {
                COOL_SHADOW
            } else {
                WARM_SHADOW
            };
            let dark = 1.0 - 0.9 * depth * s;
            // Fullest a third of the way down, in the half tone.
            let full = 6.75 * s * (1.0 - s) * (1.0 - s);
            (
                self.lightness * dark,
                self.chroma * (1.0 + 0.3 * full - 0.12 * s * s) * dark.powf(0.4),
                toward(hue) * (light.abs() * 4.0).min(1.0) * s,
                0.04 * light.abs() * s * self.lightness,
                hue,
            )
        } else {
            let s = (at - BASE_AT) / (1.0 - BASE_AT);
            let hue = if light >= 0.0 { WARM_LIGHT } else { COOL_LIGHT };
            // A dark surface gives back less of the light.
            let lift = (0.35 + 0.6 * depth) * (0.35 + 0.65 * self.lightness);
            (
                self.lightness + (1.0 - self.lightness).max(0.0) * lift * s,
                self.chroma * (1.0 - 0.45 * s),
                toward(hue) * light.abs() * 0.4 * s,
                0.035 * light.abs() * s,
                hue,
            )
        };
        // The tint is the light's own color. It hardly shows on a strong
        // color, and gives a gray the only hue it gets.
        let (sin, cos) = (self.hue + turned).to_radians().sin_cos();
        let (tint_sin, tint_cos) = tint_hue.to_radians().sin_cos();
        [
            lightness,
            chroma * cos + tint * tint_cos,
            chroma * sin + tint * tint_sin,
        ]
    }
}

/// How far apart the eye finds two colors: about 0.02 is just seen.
#[cfg(test)]
pub(crate) fn apart(a: [u8; 3], b: [u8; 3]) -> f32 {
    let [a, b] = [a, b].map(|rgb| lab_of(crate::color::unit(rgb).map(to_light)));
    let away = [0, 1, 2].map(|k| (a[k] - b[k]).powi(2));
    away.iter().sum::<f32>().sqrt()
}

/// An sRGB value, 0 to 1, as an amount of light.
fn to_light(value: f32) -> f32 {
    if value <= 0.04045 {
        value / 12.92
    } else {
        ((value + 0.055) / 1.055).powf(2.4)
    }
}

/// An amount of light, 0 to 1, as an sRGB value.
fn to_shown(light: f32) -> f32 {
    if light <= 0.003_130_8 {
        light.max(0.0) * 12.92
    } else {
        1.055 * light.powf(1.0 / 2.4) - 0.055
    }
}

type Matrix = [[f32; 3]; 3];

/// The published matrices of OKLab: linear sRGB to the eye's three cones,
/// and their cube roots to lightness and the two color axes.
const TO_CONES: Matrix = [
    [0.412_221_46, 0.536_332_55, 0.051_445_995],
    [0.211_903_5, 0.680_699_5, 0.107_396_96],
    [0.088_302_46, 0.281_718_85, 0.629_978_7],
];
const TO_LAB: Matrix = [
    [0.210_454_26, 0.793_617_8, -0.004_072_047],
    [1.977_998_5, -2.428_592_2, 0.450_593_7],
    [0.025_904_037, 0.782_771_77, -0.808_675_77],
];
const FROM_LAB: Matrix = [
    [1.0, 0.396_337_78, 0.215_803_76],
    [1.0, -0.105_561_346, -0.063_854_17],
    [1.0, -0.089_484_18, -1.291_485_5],
];
const FROM_CONES: Matrix = [
    [4.076_741_7, -3.307_711_6, 0.230_969_94],
    [-1.268_438, 2.609_757_4, -0.341_319_4],
    [-0.004_196_086_3, -0.703_418_6, 1.707_614_7],
];

fn times(matrix: &Matrix, value: [f32; 3]) -> [f32; 3] {
    matrix.map(|row| row[0] * value[0] + row[1] * value[1] + row[2] * value[2])
}

/// Linear sRGB in OKLab.
fn lab_of(light: [f32; 3]) -> [f32; 3] {
    times(&TO_LAB, times(&TO_CONES, light).map(f32::cbrt))
}

/// OKLab in linear sRGB, which may lie outside 0 to 1.
fn light_of(lab: [f32; 3]) -> [f32; 3] {
    times(
        &FROM_CONES,
        times(&FROM_LAB, lab).map(|cone| cone * cone * cone),
    )
}

/// How far outside 0 to 1 still rounds to the same color.
const SLACK: f32 = 2e-4;

/// `lab` in linear sRGB, its chroma lowered until a screen can show it.
/// Cutting off each channel instead would change its hue and lightness.
fn within([lightness, a, b]: [f32; 3]) -> [f32; 3] {
    let shown = |light: &[f32; 3]| light.iter().all(|v| (-SLACK..=1.0 + SLACK).contains(v));
    let full = light_of([lightness, a, b]);
    if shown(&full) {
        return full;
    }
    let (mut low, mut high) = (0.0, 1.0);
    let mut best = light_of([lightness, 0.0, 0.0]);
    for _ in 0..14 {
        let middle = (low + high) / 2.0;
        let light = light_of([lightness, a * middle, b * middle]);
        if shown(&light) {
            (low, best) = (middle, light);
        } else {
            high = middle;
        }
    }
    best
}

#[cfg(test)]
mod tests;
