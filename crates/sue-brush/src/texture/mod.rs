//! # Paper textures
//!
//! A texture breaks a stroke up the way paper does: the paint lands on
//! the paper's high spots first and fills its valleys only as the brush
//! presses harder. A [`Paper`] is the height field (Sue's own, made by
//! rule, [`BUILTIN`], or a person's gray picture); [`TextureSettings`]
//! say how it is laid on the layer (scale, turn, brightness, contrast,
//! invert) and how it meets the stroke ([`TextureMode`], strength,
//! emphasized density, by each dab or by the whole stroke). A
//! [`Texture`] is the two together, ready to read at any layer pixel.
//!
//! Fixed paper stays registered across strokes. A brush can instead
//! scale the grain with its selected diameter or vary the deposit per
//! press. Placement stays constant across dabs, tiles and replay.
//!
//! Nothing here reads the platform's `sin`, `cos` or `powf`
//! (`paint::math`), so a textured stroke replays to the same pixels.

mod generate;
mod paper;
mod sheet;
mod strength;
mod tooth;
mod wet;

pub use generate::BUILTIN;
pub use paper::{LARGEST, Paper};
pub use tooth::DryMedium;

use crate::paint::math::{cos_sin, smoothstep, unit};
use tooth::Deposit;
use wet::Wash;

/// How a texture meets the stroke's coverage. The stored names are in
/// [`TextureMode::name`]; a name is never taken back.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum TextureMode {
    /// The paper's valleys hold paint back in proportion: an even,
    /// gentle grain at every pressure.
    #[default]
    Multiply,
    /// The valleys are taken away from the coverage: a light stroke
    /// catches only the high spots, a heavy one fills most of the paper.
    Subtract,
    /// The stroke fills the paper from its high spots down, as deep as
    /// it is strong: crisp grain, like graphite or chalk on tooth.
    Height,
    /// The darker of the stroke and the paper.
    Darken,
    /// The paper's own light and shade, carried by the stroke: high
    /// spots take the paint, valleys only part of it.
    Overlay,
}

impl TextureMode {
    /// Every mode, in menu order.
    pub const ALL: &'static [Self] = &[
        Self::Multiply,
        Self::Subtract,
        Self::Height,
        Self::Darken,
        Self::Overlay,
    ];

    /// The stored name.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Multiply => "multiply",
            Self::Subtract => "subtract",
            Self::Height => "height",
            Self::Darken => "darken",
            Self::Overlay => "overlay",
        }
    }

    /// The mode stored as `name`.
    #[must_use]
    pub fn from_name(name: &str) -> Option<Self> {
        Self::ALL.iter().copied().find(|mode| mode.name() == name)
    }
}

/// How a paper is laid on the layer and how it meets the stroke.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TextureSettings {
    /// The paper's size: 1 is one texel a pixel, 2 twice as large.
    pub scale: f32,
    /// The paper's turn, in degrees.
    pub rotation: f32,
    /// Added to the paper's heights, -1 to 1: brighter paper catches
    /// more paint.
    pub brightness: f32,
    /// -1 (flat) to 1 (every height either a valley or a high spot).
    pub contrast: f32,
    /// High spots become valleys.
    pub invert: bool,
    /// How strongly the paper breaks the stroke up, 0 to 1 (Clip
    /// Studio's "texture density"; a pen can drive it).
    pub strength: f32,
    /// How the paper meets the stroke.
    pub mode: TextureMode,
    /// The lighter the stroke, the more of the paper it shows; a full
    /// press shows half as much.
    pub emphasize: bool,
    /// Laid on every dab before dabs add up, rather than once on the
    /// whole stroke: a build-up brush then fills the paper gradually.
    pub per_dab: bool,
    /// Adjust the authored scale with the selected diameter in layer pixels.
    pub follow_size: bool,
    /// Vary the deposit once, from the recorded stroke seed. On wet
    /// papers the pigment moves while the underlying sheet stays put.
    pub vary_stroke: bool,
    /// Deposit varying pigment over a stationary sheet. Older saved strokes
    /// moved the sheet itself and must still replay that way.
    pub wet_deposit: bool,
    /// Keep the underlying drawing paper registered when changing lead
    /// widths. Only the loose particles follow the size of the tool.
    pub stationary_tooth: bool,
}

impl Default for TextureSettings {
    fn default() -> Self {
        Self {
            scale: 1.0,
            rotation: 0.0,
            brightness: 0.0,
            contrast: 0.0,
            invert: false,
            strength: 1.0,
            mode: TextureMode::Multiply,
            emphasize: false,
            per_dab: false,
            follow_size: false,
            vary_stroke: false,
            wet_deposit: false,
            stationary_tooth: false,
        }
    }
}

impl TextureSettings {
    /// Whether this built-in sheet gives a varying wash. A dry medium
    /// or a picture chosen by the artist has its own sampling instead.
    #[must_use]
    pub fn wet_paper(&self, name: &str) -> bool {
        self.wet_deposit && self.vary_stroke && matches!(name, "cold-press" | "canvas")
    }

    /// Effective texel scale for a brush whose selected size is `diameter`
    /// layer pixels. Grow more slowly than the tip so broad strokes still
    /// have fine detail. The original graphite sample is at 22.5 px.
    #[must_use]
    pub fn scale_at(&self, diameter: f32) -> f32 {
        if self.follow_size && diameter.is_finite() && diameter > 0.0 {
            let ratio = (diameter / 22.5).min(20.0);
            self.scale * crate::math::pow(0.16 + 0.84 * ratio, 0.64)
        } else {
            self.scale
        }
    }
}

/// Two frequencies of Sue's grain. The coarse deposit grows with the
/// lead. Keep the fine paper at most a fraction of a pixel per texel
/// so that large areas retain the tooth of the sheet.
#[derive(Clone, Copy, Debug)]
struct Grain {
    mean: f32,
    fine: f32,
    broad: f32,
    narrow: f32,
    deposit: Option<Deposit>,
}

impl Grain {
    fn new(paper: &Paper, scale: f32, diameter: f32, deposit: Option<Deposit>) -> Self {
        Self {
            mean: paper.mean(),
            fine: (scale * 2.8).max(1.38),
            broad: smoothstep(0.44, 1.12, scale),
            narrow: 1.0 - smoothstep(2.5, 8.0, diameter),
            deposit,
        }
    }
}

#[derive(Clone, Debug)]
enum Surface {
    Plain,
    Drawing(Grain),
    Wet(Wash),
}

/// Prepared once at press. Workers and predictions share the same
/// paper and texture coordinates, including on a re-planned tail.
#[derive(Clone, Debug)]
pub struct StrokeTexture {
    paper: std::sync::Arc<Paper>,
    settings: TextureSettings,
    origin: [f32; 2],
    surface: Surface,
    strength: Option<Box<strength::Strength>>,
    sheets: std::sync::Arc<sheet::Sheets>,
    by: f32,
    /// Where on it the layer's pixel `[0, 0]` lies.
    place: [f32; 2],
}

impl StrokeTexture {
    /// Lay the selected paper at the start of one recorded stroke.
    #[must_use]
    pub fn new(
        paper: std::sync::Arc<Paper>,
        choice: &crate::paint::TextureChoice,
        diameter: f32,
        seed: u64,
    ) -> Self {
        Self::for_medium(paper, choice, diameter, seed, None)
    }

    /// A material only changes the varying deposit on Sue's drawing
    /// paper. An artist's picture or fixed paper keeps its own surface.
    pub(crate) fn for_medium(
        paper: std::sync::Arc<Paper>,
        choice: &crate::paint::TextureChoice,
        diameter: f32,
        seed: u64,
        medium: Option<DryMedium>,
    ) -> Self {
        let mut settings = choice.settings;
        settings.scale = settings.scale_at(diameter);
        let origin = if settings.vary_stroke {
            use crate::math::chance;
            [
                chance(seed, 0, 0x6772_6169_6e78) * paper.width() as f32,
                chance(seed, 0, 0x6772_6169_6e79) * paper.height() as f32,
            ]
        } else {
            [0.0; 2]
        };
        let surface = match &choice.paper {
            crate::paint::PaperChoice::Builtin(name) if settings.vary_stroke && name == "grain" => {
                let deposit = medium.map(|m| Deposit::new(m, seed, settings.scale));
                Surface::Drawing(Grain::new(&paper, settings.scale, diameter, deposit))
            }
            crate::paint::PaperChoice::Builtin(name)
                if medium.is_none() && settings.wet_paper(name) =>
            {
                Surface::Wet(Wash::new(
                    name == "canvas",
                    choice.settings.scale,
                    settings.scale,
                    seed,
                ))
            }
            _ => Surface::Plain,
        };
        Self {
            paper,
            settings,
            origin,
            surface,
            strength: None,
            sheets: std::sync::Arc::default(),
            by: 1.0,
            place: [0.0; 2],
        }
    }

    /// Reads the paper for a stroke painted `by` times as large as it
    /// was drawn: the same grain, larger.
    pub(crate) fn enlarge(&mut self, by: f32) {
        self.by = by;
        // What was worked out lies elsewhere now.
        self.sheets = std::sync::Arc::default();
    }

    /// The layer's pixel `[0, 0]` lies on `at` of the sheet, in layer
    /// pixels: strokes with pixels of their own lie on one sheet then.
    pub(crate) fn lay_at(&mut self, at: [f32; 2]) {
        self.place = at;
        self.sheets = std::sync::Arc::default();
    }

    pub(crate) fn enable_driver(&mut self, diameter: f32) {
        if !self.per_dab() {
            self.strength = Some(Box::new(strength::Strength::new(diameter)));
        }
    }

    pub(crate) fn record_driver(&mut self, points: &[crate::input::StrokePoint], tail: bool) {
        if let Some(field) = self.strength.as_mut() {
            field.record(points, tail);
        }
    }

    pub(crate) fn per_dab(&self) -> bool {
        self.settings.per_dab
    }

    pub(crate) fn texture(&self) -> Texture<'_> {
        let (grain, wash) = match &self.surface {
            Surface::Plain => (None, None),
            Surface::Drawing(grain) => (Some(*grain), None),
            Surface::Wet(wash) => (None, Some(wash)),
        };
        Texture {
            origin: self.origin,
            strength: self.strength.as_deref(),
            grain,
            wash,
            sheets: Some(&self.sheets),
            pixel: 1.0 / self.by,
            place: self.place,
            ..Texture::new(&self.paper, self.settings)
        }
    }
}

/// A paper laid on the layer: read it at any layer pixel.
#[derive(Clone, Copy, Debug)]
pub struct Texture<'a> {
    paper: &'a Paper,
    settings: TextureSettings,
    /// The turn back into the paper's frame, and one over the scale.
    cos: f32,
    sin: f32,
    inverse_scale: f32,
    origin: [f32; 2],
    grain: Option<Grain>,
    wash: Option<&'a Wash>,
    strength: Option<&'a strength::Strength>,
    gain: f32,
    /// The heights already worked out under this stroke.
    sheets: Option<&'a sheet::Sheets>,
    /// How many layer pixels wide a painted pixel is: 1, or less for a
    /// stroke painted larger than it was drawn.
    pixel: f32,
    /// Where on the paper the layer's pixel `[0, 0]` lies.
    place: [f32; 2],
}

impl<'a> Texture<'a> {
    /// `paper` laid as `settings` say. A scale that is not a positive
    /// number is 1.
    #[must_use]
    pub fn new(paper: &'a Paper, settings: TextureSettings) -> Self {
        let scale = if settings.scale.is_finite() && settings.scale > 1.0e-3 {
            settings.scale
        } else {
            1.0
        };
        let (cos, sin) = cos_sin(settings.rotation);
        let contrast = if settings.contrast.is_finite() {
            settings.contrast.clamp(-1.0, 1.0)
        } else {
            0.0
        };
        // Contrast 1 is a gain of 20 (all but a step), -1 is flat.
        let gain = if contrast >= 0.0 {
            1.0 / (1.0 - contrast * 0.95)
        } else {
            1.0 + contrast
        };
        Self {
            paper,
            settings,
            cos,
            sin,
            inverse_scale: 1.0 / scale,
            origin: [0.0; 2],
            grain: None,
            wash: None,
            strength: None,
            gain,
            sheets: None,
            pixel: 1.0,
            place: [0.0; 2],
        }
    }

    /// The settings.
    #[must_use]
    pub const fn settings(&self) -> &TextureSettings {
        &self.settings
    }

    /// The paper's height under the pixel center `p` (layer pixels), 0
    /// (a valley) to 1 (a high spot), after the turn, scale, inversion,
    /// brightness and contrast.
    #[must_use]
    pub fn height(&self, p: [f32; 2]) -> f32 {
        let (x, y) = (p[0], p[1]);
        let across = self.cos * x + self.sin * y;
        let down = -self.sin * x + self.cos * y;
        let u = across * self.inverse_scale;
        let v = down * self.inverse_scale;
        let x = u + self.origin[0];
        let y = v + self.origin[1];
        let mut t = if let Some(Grain {
            mean,
            fine,
            deposit,
            ..
        }) = self.grain
        {
            // Keep a fine, shared tooth under the varying graphite.
            // Mixing two frequencies breaks up tile repeats. Center
            // both on the real paper mean, with weights whose squares
            // sum to one, so mixing doesn't wash out or fill the grain.
            // Limit magnification of single, unfiltered noise texels.
            let tooth = if self.settings.stationary_tooth && deposit.is_some() {
                tooth::sheet(self.paper, across, down)
            } else {
                self.paper
                    .sample(-v * fine, u * fine, self.inverse_scale * fine)
            };
            if let Some(deposit) = deposit {
                deposit.sample(self, u, v, tooth, mean)
            } else {
                let shifted = self.paper.sample(x, y, self.inverse_scale.max(1.30));
                mean + 0.74 * (shifted - mean) + 0.67 * (tooth - mean)
            }
        } else if let Some(wash) = self.wash {
            wash.sample(self.paper, across, down, self.origin)
        } else {
            self.paper.sample(x, y, self.inverse_scale)
        };
        if self.settings.invert {
            t = 1.0 - t;
        }
        let brightness = if self.settings.brightness.is_finite() {
            self.settings.brightness.clamp(-1.0, 1.0)
        } else {
            0.0
        };
        unit((t - 0.5) * self.gain + 0.5 + brightness)
    }

    /// `coverage` (0 to 1) at pixel center `p` broken up by the paper,
    /// with the settings' strength.
    #[must_use]
    pub fn apply(&self, coverage: f32, p: [f32; 2]) -> f32 {
        self.apply_with(coverage, p, self.strength_at(p))
    }

    /// The strength at pixel center `p`: the settings', or what the pen
    /// made of it there.
    fn strength_at(&self, p: [f32; 2]) -> f32 {
        self.strength.map_or(self.settings.strength, |field| {
            field.at(p.map(|v| v * self.pixel), self.settings.strength)
        })
    }

    /// [`Self::apply`] to the coverage of the pixels of layer row `y`
    /// from column `x0` on.
    pub(crate) fn apply_all(&self, y: i32, x0: i32, cover: &mut [f32]) {
        self.apply_row(y, x0, cover, |p| self.strength_at(p));
    }

    /// [`Self::apply`] with `strength` (0 to 1) in place of the
    /// settings', for a strength a pen drives.
    #[must_use]
    pub fn apply_with(&self, coverage: f32, p: [f32; 2], strength: f32) -> f32 {
        self.lay(coverage, strength, || self.under(p))
    }

    /// The paper's height under the painted pixel at `p`.
    fn under(&self, p: [f32; 2]) -> f32 {
        let [x, y] = self.place;
        self.height([p[0] * self.pixel + x, p[1] * self.pixel + y])
    }

    /// `coverage` where the paper is `height` high.
    fn lay(&self, coverage: f32, strength: f32, height: impl FnOnce() -> f32) -> f32 {
        let c = unit(coverage);
        if c == 0.0 {
            return 0.0;
        }
        let mut s = unit(strength);
        if self.settings.emphasize {
            s = unit(s * (2.0 - c));
        }
        if s == 0.0 {
            return c;
        }
        let mut t = height();
        if let Some(deposit) = self.grain.and_then(|grain| grain.deposit) {
            t = deposit.contact(self.settings.mode, t, c);
        }
        let textured = match self.settings.mode {
            TextureMode::Multiply => c * (1.0 - s * (1.0 - t)),
            TextureMode::Subtract => (c - s * (1.0 - t)).max(0.0),
            TextureMode::Height => {
                // The paint sinks into the paper as deep as the stroke
                // is strong: from the high spots down to `1 - depth`. The
                // texture's strength holds the deepest reach back, so a
                // full stroke still leaves the deepest valleys open (a
                // twelfth of the range is the soft edge of each bump).
                // Where it reaches, it lays darker than the stroke's mean
                // (a grain of graphite is dark).
                // A valley can swallow an entire fine line. Keep a
                // continuous core under leads only a few pixels wide.
                if self.settings.follow_size
                    && let Some(grain) = self.grain
                {
                    s *= 1.0 - 0.45 * grain.narrow;
                }
                if let Some(film) = self
                    .grain
                    .and_then(|g| g.deposit)
                    .and_then(|d| d.film(t, c))
                {
                    return unit(c + s * (film - c));
                }
                let depth = c * (1.0 - 0.45 * s);
                let height = t - (1.0 - depth);
                let crisp = if let Some(grain) = self.grain {
                    // A broad lead leaves softer midtones. Preserve a
                    // graded deposit between the dark grains instead of
                    // enlarging stark black and white patches.
                    let radius = 0.10 + 0.16 * grain.broad;
                    let reached = smoothstep(-radius, radius, height + 0.06);
                    let sharp = reached * (0.5 + 0.5 * c);
                    let film = c * (t + 0.25 * grain.broad * (1.0 - t));
                    sharp + (film - sharp) * (0.10 + 0.34 * grain.broad)
                } else {
                    smoothstep(-0.12, 0.0, height) * (0.5 + 0.5 * c)
                };
                c + (crisp - c) * s
            }
            TextureMode::Darken => c + (c.min(t) - c) * s,
            TextureMode::Overlay => {
                // The paper overlaid by the stroke: a full stroke keeps
                // the high spots full and lightens the valleys toward
                // the paper, a half stroke is the paper's own shade. It
                // never lays more than the stroke.
                let o = if t < 0.5 {
                    2.0 * t * c
                } else {
                    1.0 - 2.0 * (1.0 - t) * (1.0 - c)
                };
                c + (o.min(c) - c) * s
            }
        };
        unit(textured)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn stripes() -> Paper {
        // Columns alternate between a high spot and a valley.
        let texels: Vec<f32> = (0..16 * 16)
            .map(|i| if (i % 16) % 2 == 0 { 1.0 } else { 0.0 })
            .collect();
        Paper::from_texels(16, 16, &texels).expect("a paper")
    }

    #[test]
    fn every_mode_has_a_name_that_reads_back() {
        for &mode in TextureMode::ALL {
            assert_eq!(TextureMode::from_name(mode.name()), Some(mode));
        }
        assert_eq!(TextureMode::from_name("nope"), None);
    }

    #[test]
    fn high_spots_take_paint_and_valleys_hold_it_back() {
        let paper = stripes();
        for &mode in TextureMode::ALL {
            let texture = Texture::new(
                &paper,
                TextureSettings {
                    mode,
                    ..TextureSettings::default()
                },
            );
            let high = texture.apply(0.6, [0.5, 0.5]);
            let low = texture.apply(0.6, [1.5, 0.5]);
            assert!(high > low, "{mode:?}: {high} against {low}");
            assert_eq!(texture.apply(0.0, [0.5, 0.5]), 0.0, "{mode:?}");
        }
    }

    #[test]
    fn height_mode_fills_deeper_as_the_brush_presses_harder() {
        let ramp: Vec<f32> = (0..16 * 16).map(|i| (i % 16) as f32 / 15.0).collect();
        let paper = Paper::from_texels(16, 16, &ramp).expect("a paper");
        let texture = Texture::new(
            &paper,
            TextureSettings {
                mode: TextureMode::Height,
                ..TextureSettings::default()
            },
        );
        let filled = |c: f32| {
            (0..16)
                .filter(|&x| texture.apply(c, [x as f32 + 0.5, 0.5]) > 0.5 * c)
                .count()
        };
        assert!(filled(0.3) < filled(0.6));
        assert!(filled(0.6) < filled(1.0));
        // A full stroke fills about half the paper at full strength: the
        // deepest valleys stay open, as on real tooth.
        assert!((7..=11).contains(&filled(1.0)), "{}", filled(1.0));
    }

    #[test]
    fn invert_brightness_contrast_and_turn_change_the_paper() {
        let paper = stripes();
        let plain = Texture::new(&paper, TextureSettings::default());
        let inverted = Texture::new(
            &paper,
            TextureSettings {
                invert: true,
                ..TextureSettings::default()
            },
        );
        assert!((plain.height([0.5, 0.5]) - (1.0 - inverted.height([0.5, 0.5]))).abs() < 1.0e-5);
        let bright = Texture::new(
            &paper,
            TextureSettings {
                brightness: 0.5,
                ..TextureSettings::default()
            },
        );
        assert!(bright.height([1.5, 0.5]) > plain.height([1.5, 0.5]));
        let flat = Texture::new(
            &paper,
            TextureSettings {
                contrast: -1.0,
                ..TextureSettings::default()
            },
        );
        assert!((flat.height([0.5, 0.5]) - 0.5).abs() < 1.0e-5);
        // A quarter turn makes the columns rows.
        let turned = Texture::new(
            &paper,
            TextureSettings {
                rotation: 90.0,
                ..TextureSettings::default()
            },
        );
        assert!((turned.height([0.5, 3.5]) - turned.height([7.5, 3.5])).abs() < 1.0e-4);
        assert!((turned.height([0.5, 0.5]) - turned.height([0.5, 1.5])).abs() > 0.9);
        // Twice the scale: each stripe two pixels wide.
        let large = Texture::new(
            &paper,
            TextureSettings {
                scale: 2.0,
                ..TextureSettings::default()
            },
        );
        assert!(large.height([1.0, 0.5]) > 0.9 && large.height([3.0, 0.5]) < 0.1);
    }

    #[test]
    fn emphasized_density_shows_more_paper_in_light_strokes() {
        let paper = stripes();
        let settings = TextureSettings {
            strength: 0.5,
            ..TextureSettings::default()
        };
        let plain = Texture::new(&paper, settings);
        let emphasized = Texture::new(
            &paper,
            TextureSettings {
                emphasize: true,
                ..settings
            },
        );
        let valley = [1.5, 0.5];
        assert!(emphasized.apply(0.3, valley) < plain.apply(0.3, valley));
        assert!((emphasized.apply(1.0, valley) - plain.apply(1.0, valley)).abs() < 1.0e-5);
    }
}
