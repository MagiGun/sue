//! Tonal corrections and filters that rewrite a layer's pixels.
//!
//! Each [`Filter`] works on straight RGBA pixels of 8 or 16 bits a
//! channel. With a selection, the
//! result is mixed in by the selection's coverage, so only the selected
//! area changes. The studio previews a filter in place and records the
//! changed rectangle as one undo step when it is applied.

use crate::depth::Depth;
use crate::select::Selection;

/// A pixel operation with its settings.
#[derive(Clone, Copy, Debug, PartialEq)]
#[allow(clippy::large_enum_variant, reason = "one filter is set up at a time")]
pub enum Filter {
    /// Turns every color into its opposite.
    Invert,
    /// Brightness and contrast, each -1 to 1.
    BrightnessContrast {
        /// Lighter above 0.
        brightness: f32,
        /// Stronger above 0.
        contrast: f32,
    },
    /// Turns hue, saturation and luminosity.
    HueSaturation {
        /// Degrees, -180 to 180.
        hue: f32,
        /// -1 (gray) to 1.
        saturation: f32,
        /// -1 (black) to 1 (white).
        luminosity: f32,
    },
    /// Fewer tones per channel.
    Posterize {
        /// Tones per channel, 2 to 32.
        levels: u32,
    },
    /// Black or white by brightness.
    Binarize {
        /// The brightness that turns white, 0 to 1.
        threshold: f32,
    },
    /// A soft blur.
    GaussianBlur {
        /// Radius in pixels.
        radius: f32,
    },
    /// Crisper edges.
    Sharpen {
        /// 0 to 3.
        amount: f32,
    },
    /// Square blocks of one color.
    Mosaic {
        /// Block side in pixels.
        size: u32,
    },
    /// Motion Blur: smeared along a direction.
    MotionBlur {
        /// The direction, degrees.
        angle: f32,
        /// How far, pixels.
        distance: f32,
    },
    /// Radial Blur: spun round its centre.
    RadialBlur {
        /// How far round, degrees.
        angle: f32,
        /// The centre, as a share of the layer's width and height (0.5,
        /// 0.5 is the middle).
        center: [f32; 2],
    },
    /// Zoom Blur: streaked toward its centre.
    ZoomBlur {
        /// How far, 0 to 1 of the way.
        amount: f32,
        /// The centre, as a share of the layer's width and height.
        center: [f32; 2],
    },
    /// Smooth: jagged edges softened.
    Smooth,
    /// Remove Dust: specks no larger than `size` cleared.
    Dust {
        /// The largest speck, pixels.
        size: u32,
    },
    /// Line Width: lines thickened (or, below 0, thinned) by pixels.
    LineWidth {
        /// Pixels; negative thins.
        by: f32,
    },
    /// Wave: rows and columns shifted along a wave.
    Wave {
        /// How far, pixels.
        amplitude: f32,
        /// How long a wave is, pixels.
        wavelength: f32,
    },
    /// Pinch: drawn into the middle, or (below 0) swelled out.
    Pinch {
        /// -1 to 1.
        amount: f32,
    },
    /// Polar Coordinates: rows wrapped round the middle (or back again).
    Polar {
        /// Back from round to straight.
        inverse: bool,
    },
    /// Ripple: rings spreading from the middle.
    Ripple {
        /// How far, pixels.
        amplitude: f32,
        /// How far apart, pixels.
        wavelength: f32,
    },
    /// Fisheye: bulged like a wide lens.
    Fisheye {
        /// 0 to 1.
        amount: f32,
    },
    /// Twirl: turned round the middle, most at the middle.
    Twirl {
        /// Degrees at the middle; negative turns the other way.
        angle: f32,
    },
    /// ZigZag: rings bent back and forth like a stone dropped in water.
    ZigZag {
        /// How far, pixels.
        amplitude: f32,
        /// How many folds from the middle to the edge.
        folds: f32,
    },
    /// Smart Smoothing: jagged, stair-stepped edges of line art made
    /// smooth and anti-aliased, lines kept as thick and as dark.
    SmartSmooth {
        /// 0 to 1: how far the smoothing reaches (Weak, Medium and Strong
        /// are [`SMART_LEVELS`]).
        strength: f32,
        /// Specks of a pixel or two cleared first.
        remove_noise: bool,
    },
    /// Quick Filters and Quick Effects: a one-click look (see
    /// [`crate::quick`]) at a strength.
    Quick {
        /// A Quick Effect (else a Quick Filter).
        effect: bool,
        /// Which look.
        look: u8,
        /// 0 to 1.
        strength: f32,
    },
    /// Lens Blur: each pixel the average of a disc, as an out of focus lens
    /// blurs.
    LensBlur {
        /// The disc's radius, pixels.
        radius: u32,
    },
    /// Remove JPEG Noise: the blocks and ringing of a JPEG smoothed away,
    /// edges kept.
    JpegNoise {
        /// 0 to 1.
        strength: f32,
    },
    /// Crystallize: cells of one color each, round scattered points.
    Crystallize {
        /// How big a cell is, pixels.
        size: u32,
    },
    /// Chromatic Aberration: red and blue pulled apart toward the edges.
    Aberration {
        /// Pixels at the edge.
        shift: f32,
    },
    /// Glow (Clip Studio Paint 5.1): soft light of `rgb` round what is
    /// drawn.
    Glow {
        /// How far it spreads, pixels.
        radius: f32,
        /// How bright, 0 to 2.
        strength: f32,
        /// Its color.
        rgb: [u8; 3],
    },
    /// Drop Shadow (Clip Studio Paint 5.1): a soft shadow of `rgb` under
    /// what is drawn, `dx`, `dy` away.
    DropShadow {
        /// Across, pixels.
        dx: f32,
        /// Down, pixels.
        dy: f32,
        /// How soft, pixels.
        blur: f32,
        /// How dark, 0 to 1.
        opacity: f32,
        /// Its color.
        rgb: [u8; 3],
    },
    /// Inflate (Clip Studio Paint 5.1): what is drawn swells as if
    /// puffed up, lit from the top left.
    Inflate {
        /// How round, pixels.
        size: f32,
        /// How strong the light and shade, 0 to 1.
        depth: f32,
    },
    /// Retro: faded, warm, darker toward the edges, with grain.
    Retro {
        /// 0 to 1.
        amount: f32,
    },
    /// Perlin Noise: smooth noise in gray, layers of it each finer than
    /// the last.
    PerlinNoise {
        /// How large the coarsest layer is, pixels.
        scale: f32,
        /// How strong the contrast, 0 to 2.
        amplitude: f32,
        /// How much each finer layer keeps of the one before, 0 to 1.
        attenuation: f32,
        /// How many layers, 1 to 8.
        repetition: u32,
        /// Where the pattern starts, pixels across and down.
        offset: [f32; 2],
    },
    /// Clouds: smooth noise between two colors.
    Clouds {
        /// The dark color.
        from: [u8; 3],
        /// The light color.
        to: [u8; 3],
    },
    /// Unsharp Mask: edges sharpened by a blurred copy.
    Unsharp {
        /// Blur radius, pixels.
        radius: f32,
        /// How much, 0 to 5.
        amount: f32,
        /// Differences smaller than this stay, 0 to 1.
        threshold: f32,
    },
    /// Line Extraction: the lines of a photo or scan as black line art on
    /// clear, from a difference of gaussians, with dark areas filled.
    LineExtraction {
        /// How faint an edge still becomes a line, 0 to 1.
        sensitivity: f32,
        /// Areas darker than this fill black, 0 (none) to 1.
        black: f32,
        /// How much the picture is smoothed first, in pixels.
        smooth: f32,
    },
    /// Grain.
    Noise {
        /// 0 to 1.
        amount: f32,
    },
    /// A line of one pixel round what is drawn.
    Outline(crate::pixel::edit::Outline),
    /// Gives every pixel one of a few colors.
    Reduce(crate::pixel::palette::Reduce),
    /// Gives every pixel of exactly one color another.
    ReplaceColor {
        /// The color looked for.
        from: [u8; 3],
        /// What it becomes.
        to: [u8; 3],
    },
    /// Every pixel in one color, keeping its alpha.
    Recolor {
        /// The new color.
        rgb: [u8; 3],
    },
    /// Light areas become transparent, dark ones stay, in one color.
    BrightnessToOpacity {
        /// The color left behind.
        rgb: [u8; 3],
    },
    /// Tone Curve: a curve for all channels, then one for each.
    ToneCurve {
        /// All of red, green and blue.
        rgb: sue_model::Response,
        /// Red alone.
        red: sue_model::Response,
        /// Green alone.
        green: sue_model::Response,
        /// Blue alone.
        blue: sue_model::Response,
        /// The channel being edited (0 all, then red, green, blue).
        channel: u8,
    },
    /// Level Correction: the input's black, middle and white points, and
    /// the output's black and white.
    Levels {
        /// Input black, 0 to 1.
        black: f32,
        /// Input white, 0 to 1.
        white: f32,
        /// Middle gray's gamma, 0.1 to 10 (1 leaves it).
        gamma: f32,
        /// Output black, 0 to 1.
        out_black: f32,
        /// Output white, 0 to 1.
        out_white: f32,
    },
    /// Color Balance: shifts toward red, green and blue (or away, to cyan,
    /// magenta and yellow) in the shadows, midtones and highlights.
    ColorBalance {
        /// For shadows, midtones and highlights: red, green and blue shifts,
        /// -1 to 1.
        shifts: [[f32; 3]; 3],
        /// The range being edited (0 shadows, 1 midtones, 2 highlights).
        range: u8,
    },
    /// Gradient Map: brightness picks a color from a gradient.
    GradientMap {
        /// The color of black.
        from: [u8; 3],
        /// The color of white.
        to: [u8; 3],
    },
    /// Manga focus lines toward the middle (Clip Studio Paint's saturated
    /// lines).
    FocusLines {
        /// How many lines.
        count: u32,
        /// The clear middle, 0 to 1 of the way out.
        gap: f32,
        /// Line width at the base, in pixels.
        width: f32,
        /// How much the lengths vary, 0 to 1.
        jitter: f32,
        /// A different scatter for each number.
        seed: u32,
        /// The ink.
        rgb: [u8; 3],
    },
    /// Manga speed lines, parallel (Clip Studio Paint's streamlines).
    SpeedLines {
        /// How many lines.
        count: u32,
        /// Their direction in degrees.
        angle: f32,
        /// Line width in the middle, in pixels.
        width: f32,
        /// How much the lengths vary, 0 to 1.
        jitter: f32,
        /// A different scatter for each number.
        seed: u32,
        /// The ink.
        rgb: [u8; 3],
    },
    /// Screentone dots.
    Tone {
        /// How much of the area the dots cover, 0 to 1.
        density: f32,
        /// Dot spacing in pixels.
        cell: f32,
        /// The screen's angle in degrees.
        angle: f32,
        /// The ink.
        rgb: [u8; 3],
    },
    /// Gradient Map with stops: brightness picks a color, and an opacity
    /// that mixes it over the original, from a gradient of stops.
    Gradient {
        /// The gradient, with the main and sub colors filled in.
        map: crate::gradient_map::GradientMap,
    },
    /// Level Correction for all channels and for red, green and blue
    /// alone: each set is input black, white, gamma, output black, white.
    ChannelLevels {
        /// RGB first, then red, green and blue.
        sets: [[f32; 5]; 4],
        /// The set being edited (0 RGB, then red, green, blue).
        channel: u8,
    },
    /// Curved Surface: the picture as if on a ball or a cylinder, bulged
    /// out (above 0) or pressed in.
    CurvedSurface {
        /// -1 to 1.
        amount: f32,
        /// 0 both ways (a ball), 1 across, 2 up and down (a cylinder).
        axis: u8,
    },
    /// Artistic: the picture as a painting, flat colors and drawn lines.
    Artistic {
        /// 0 colors and lines, 1 lines only, 2 colors only.
        process: u8,
        /// Line thickness, pixels.
        line_width: f32,
        /// Line simplicity, 0 (every detail) to 1 (only the big shapes).
        simplicity: f32,
        /// Line density, 0 (few) to 1 (many).
        density: f32,
        /// Line opacity, 0 to 1.
        line_opacity: f32,
        /// Soft line edges.
        antialias: bool,
        /// Color blending: how much of the original color stays, 0 to 1.
        blending: f32,
        /// Color blur, pixels.
        color_blur: f32,
        /// Number of colors a channel, 2 to 32.
        colors: u32,
    },
}

/// Smart Smoothing's three intensities, Weak, Medium and Strong, as the
/// strength they run at.
pub const SMART_LEVELS: [f32; 3] = [0.3, 0.6, 1.0];

/// A Level Correction set that changes nothing.
pub const LEVELS_SAME: [f32; 5] = [0.0, 1.0, 1.0, 0.0, 1.0];

/// One channel's value through a Level Correction set.
fn level(value: f32, [black, white, gamma, out_black, out_white]: [f32; 5]) -> f32 {
    let t = ((value - black) / (white - black).max(1e-4)).clamp(0.0, 1.0);
    out_black + (out_white - out_black) * t.powf(1.0 / gamma.max(0.01))
}

impl Filter {
    /// What people read.
    #[must_use]
    pub fn label(&self) -> String {
        match self {
            Self::Invert => tr!("reverse-gradient"),
            Self::BrightnessContrast { .. } => tr!("brightness-contrast"),
            Self::HueSaturation { .. } => tr!("hue-saturation-luminosity"),
            Self::Posterize { .. } => tr!("posterization"),
            Self::Binarize { .. } => tr!("binarization"),
            Self::GaussianBlur { .. } => tr!("gaussian-blur"),
            Self::Sharpen { .. } => tr!("sharpen"),
            Self::Mosaic { .. } => tr!("mosaic"),
            Self::LineExtraction { .. } => tr!("line-extraction"),
            Self::MotionBlur { .. } => tr!("motion-blur"),
            Self::RadialBlur { .. } => tr!("radial-blur"),
            Self::ZoomBlur { .. } => tr!("zoom-blur"),
            Self::Smooth => tr!("smoothing"),
            Self::Dust { .. } => tr!("remove-dust"),
            Self::LineWidth { .. } => tr!("line-width"),
            Self::Wave { .. } => tr!("wave"),
            Self::Pinch { .. } => tr!("pinch"),
            Self::Polar { .. } => tr!("polar-coordinates"),
            Self::Ripple { .. } => tr!("ripple"),
            Self::Fisheye { .. } => tr!("fisheye"),
            Self::Twirl { .. } => tr!("twirl"),
            Self::ZigZag { .. } => tr!("zigzag"),
            Self::Crystallize { .. } => tr!("crystallize"),
            Self::LensBlur { .. } => tr!("lens-blur"),
            Self::SmartSmooth { .. } => tr!("smart-smoothing"),
            Self::Quick { effect, look, .. } => crate::quick::name(*effect, *look),
            Self::JpegNoise { .. } => tr!("remove-jpeg-noise"),
            Self::Aberration { .. } => tr!("chromatic-aberration"),
            Self::Glow { .. } => tr!("glow"),
            Self::DropShadow { .. } => tr!("drop-shadow"),
            Self::Inflate { .. } => tr!("inflate"),
            Self::Retro { .. } => tr!("retro"),
            Self::PerlinNoise { .. } => tr!("perlin-noise"),
            Self::Clouds { .. } => tr!("clouds"),
            Self::Unsharp { .. } => tr!("unsharp-mask"),
            Self::Noise { .. } => tr!("add-noise"),
            Self::Recolor { .. } => tr!("change-color-to-drawing-color"),
            Self::Outline(_) => tr!("pixel-outline"),
            Self::Reduce(_) => tr!("reduce-colors"),
            Self::ReplaceColor { .. } => tr!("replace-color"),
            Self::BrightnessToOpacity { .. } => tr!("convert-brightness-to-opacity"),
            Self::ToneCurve { .. } => tr!("tone-curve"),
            Self::Levels { .. } => tr!("level-correction"),
            Self::ColorBalance { .. } => tr!("color-balance"),
            Self::GradientMap { .. } => tr!("gradient-map"),
            Self::FocusLines { .. } => tr!("focus-lines"),
            Self::SpeedLines { .. } => tr!("speed-lines"),
            Self::Tone { .. } => tr!("screentone"),
            Self::Gradient { .. } => tr!("gradient-map"),
            Self::ChannelLevels { .. } => tr!("level-correction"),
            Self::CurvedSurface { .. } => tr!("curved-surface"),
            Self::Artistic { .. } => tr!("artistic"),
        }
    }

    /// The richer form a dialog edits: Level Correction with its channels
    /// and Gradient Map with stops. Every other filter as it is.
    #[must_use]
    pub fn upgraded(self) -> Self {
        match self {
            Self::Levels {
                black,
                white,
                gamma,
                out_black,
                out_white,
            } => Self::ChannelLevels {
                sets: [
                    [black, white, gamma, out_black, out_white],
                    LEVELS_SAME,
                    LEVELS_SAME,
                    LEVELS_SAME,
                ],
                channel: 0,
            },
            Self::GradientMap { from, to } => Self::Gradient {
                map: crate::gradient_map::GradientMap::two(from, to),
            },
            other => other,
        }
    }

    /// Runs the filter over a layer's pixels. `offset` is where the layer
    /// sits in the picture, for reading the selection.
    pub fn apply<S: Depth>(
        &self,
        pixels: &mut [S],
        width: u32,
        height: u32,
        selection: Option<&Selection>,
        offset: [i64; 2],
    ) {
        let original = selection.map(|_| pixels.to_vec());
        match *self {
            Self::GaussianBlur { radius } => blur(pixels, width, height, radius),
            Self::Sharpen { amount } => {
                let mut soft = pixels.to_vec();
                blur(&mut soft, width, height, 1.0);
                let stride = width as usize * 4;
                by_rows(pixels, stride, |y, row| {
                    for (pixel, soft) in row.iter_mut().zip(&soft[y * stride..][..stride]) {
                        let value = pixel.level() + (pixel.level() - soft.level()) * amount;
                        *pixel = S::round(value);
                    }
                });
            }
            Self::Mosaic { size } => mosaic(pixels, width, height, size.max(1)),
            Self::Outline(outline) => outline.apply(pixels, width),
            Self::Reduce(reduce) => reduce.apply(pixels, width, offset),
            Self::ReplaceColor { from, to } => {
                by_rows(pixels, width as usize * 4, |_, row| {
                    for pixel in row.as_chunks_mut::<4>().0 {
                        let rgb = [0, 1, 2].map(|i| pixel[i].level().round() as u8);
                        if rgb == from && pixel[3].level() > 0.0 {
                            for (channel, value) in pixel.iter_mut().zip(to) {
                                *channel = S::round(f32::from(value));
                            }
                        }
                    }
                });
            }
            Self::LineExtraction {
                sensitivity,
                black,
                smooth,
            } => extract_lines(pixels, width, height, sensitivity, black, smooth),
            Self::MotionBlur { angle, distance } => {
                let (sin, cos) = angle.to_radians().sin_cos();
                let steps = distance.round().max(1.0) as i32;
                // Each step's offset, the same for every pixel.
                let moves = along_steps(steps, |t| {
                    (cos * t * distance / 2.0, sin * t * distance / 2.0)
                });
                along(pixels, width, height, moves.len(), |x, y, step| {
                    let (dx, dy) = moves[step];
                    (x + dx, y + dy)
                });
            }
            Self::RadialBlur { angle, center } => {
                let (cx, cy) = (width as f32 * center[0], height as f32 * center[1]);
                let steps = (angle * 2.0).round().clamp(2.0, 64.0) as i32;
                let turns = along_steps(steps, |t| (angle.to_radians() / 2.0 * t).sin_cos());
                along(pixels, width, height, turns.len(), |x, y, step| {
                    let (sin, cos) = turns[step];
                    let (dx, dy) = (x - cx, y - cy);
                    (cx + dx * cos - dy * sin, cy + dx * sin + dy * cos)
                });
            }
            Self::ZoomBlur { amount, center } => {
                let (cx, cy) = (width as f32 * center[0], height as f32 * center[1]);
                let scales =
                    along_steps(24, |t| 1.0 - amount.clamp(0.0, 1.0) * 0.5 * (t + 1.0) / 2.0);
                along(pixels, width, height, scales.len(), |x, y, step| {
                    let scale = scales[step];
                    (cx + (x - cx) * scale, cy + (y - cy) * scale)
                });
            }
            Self::Smooth => blur(pixels, width, height, 0.7),
            Self::Dust { size } => {
                crate::correct::remove_dust(
                    pixels,
                    width,
                    height,
                    [0, 0, width, height],
                    size.max(1),
                );
            }
            Self::LineWidth { by } => line_width(pixels, width, height, by),
            Self::Wave {
                amplitude,
                wavelength,
            } => {
                let k = std::f32::consts::TAU / wavelength.max(1.0);
                remap(pixels, width, height, |x, y| {
                    (x + (y * k).sin() * amplitude, y + (x * k).sin() * amplitude)
                });
            }
            Self::Twirl { angle } => {
                let (cx, cy, r) = (
                    width as f32 / 2.0,
                    height as f32 / 2.0,
                    width.min(height) as f32 / 2.0,
                );
                remap(pixels, width, height, |x, y| {
                    let (dx, dy) = (x - cx, y - cy);
                    let d = dx.hypot(dy) / r.max(1.0);
                    if d >= 1.0 {
                        return (x, y);
                    }
                    let (sin, cos) = (angle.to_radians() * (1.0 - d) * (1.0 - d)).sin_cos();
                    (cx + dx * cos - dy * sin, cy + dx * sin + dy * cos)
                });
            }
            Self::ZigZag { amplitude, folds } => {
                let (cx, cy, r) = (
                    width as f32 / 2.0,
                    height as f32 / 2.0,
                    width.min(height) as f32 / 2.0,
                );
                remap(pixels, width, height, |x, y| {
                    let (dx, dy) = (x - cx, y - cy);
                    let d = dx.hypot(dy);
                    let t = d / r.max(1.0);
                    if t >= 1.0 || d < 1e-4 {
                        return (x, y);
                    }
                    // A turn back and forth with the distance, fading out.
                    let turn =
                        (t * folds * std::f32::consts::TAU).sin() * amplitude / d * (1.0 - t);
                    let (sin, cos) = turn.sin_cos();
                    (cx + dx * cos - dy * sin, cy + dx * sin + dy * cos)
                });
            }
            Self::Crystallize { size } => crystallize(pixels, width, height, size.max(2)),
            Self::LensBlur { radius } => lens_blur(pixels, width, height, radius.clamp(1, 64)),
            Self::SmartSmooth {
                strength,
                remove_noise,
            } => {
                if remove_noise {
                    crate::correct::remove_dust(pixels, width, height, [0, 0, width, height], 2);
                }
                smart_smooth(pixels, width, height, strength);
            }
            Self::CurvedSurface { amount, axis } => {
                let (cx, cy) = (width as f32 / 2.0, height as f32 / 2.0);
                let (rx, ry) = (cx.max(1.0), cy.max(1.0));
                let power = 1.0 + amount.clamp(-1.0, 1.0) * 0.8;
                let bend = |u: f32| u.signum() * u.abs().powf(power);
                remap(pixels, width, height, |x, y| {
                    let (u, v) = ((x - cx) / rx, (y - cy) / ry);
                    match axis {
                        1 if u.abs() < 1.0 => (cx + bend(u) * rx, y),
                        2 if v.abs() < 1.0 => (x, cy + bend(v) * ry),
                        1 | 2 => (x, y),
                        _ => {
                            let d = u.hypot(v);
                            if d >= 1.0 || d <= 1e-6 {
                                return (x, y);
                            }
                            let k = bend(d) / d;
                            (cx + u * k * rx, cy + v * k * ry)
                        }
                    }
                });
            }
            Self::Artistic {
                process,
                line_width: thickness,
                simplicity,
                density,
                line_opacity,
                antialias,
                blending,
                color_blur,
                colors,
            } => artistic(
                pixels,
                width,
                height,
                &Artistic {
                    process,
                    thickness,
                    simplicity,
                    density,
                    line_opacity,
                    antialias,
                    blending,
                    color_blur,
                    colors,
                },
            ),
            Self::Quick {
                effect,
                look,
                strength,
            } => crate::quick::apply(pixels, width, height, effect, look, strength),
            Self::JpegNoise { strength } => {
                remove_jpeg_noise(pixels, width, height, strength.clamp(0.0, 1.0));
            }
            Self::Pinch { amount } => {
                let (cx, cy, r) = (
                    width as f32 / 2.0,
                    height as f32 / 2.0,
                    width.min(height) as f32 / 2.0,
                );
                remap(pixels, width, height, |x, y| {
                    let (dx, dy) = (x - cx, y - cy);
                    let d = dx.hypot(dy) / r.max(1.0);
                    if d >= 1.0 {
                        return (x, y);
                    }
                    let scale = (d.powf(1.0 - amount.clamp(-1.0, 1.0) * 0.6)) / d.max(1e-4);
                    (cx + dx * scale, cy + dy * scale)
                });
            }
            Self::Polar { inverse } => {
                let (w, h) = (width as f32, height as f32);
                let (cx, cy) = (w / 2.0, h / 2.0);
                let reach = cx.hypot(cy);
                remap(pixels, width, height, |x, y| {
                    if inverse {
                        // A straight picture from a round one.
                        let theta = x / w * std::f32::consts::TAU;
                        let r = (1.0 - y / h) * reach;
                        (cx + theta.sin() * r, cy - theta.cos() * r)
                    } else {
                        let (dx, dy) = (x - cx, y - cy);
                        let theta = dx.atan2(-dy).rem_euclid(std::f32::consts::TAU);
                        (
                            theta / std::f32::consts::TAU * w,
                            (1.0 - dx.hypot(dy) / reach) * h,
                        )
                    }
                });
            }
            Self::Ripple {
                amplitude,
                wavelength,
            } => {
                let (cx, cy) = (width as f32 / 2.0, height as f32 / 2.0);
                let k = std::f32::consts::TAU / wavelength.max(1.0);
                remap(pixels, width, height, |x, y| {
                    let (dx, dy) = (x - cx, y - cy);
                    let d = dx.hypot(dy).max(1e-4);
                    let push = (d * k).sin() * amplitude;
                    (x + dx / d * push, y + dy / d * push)
                });
            }
            Self::Fisheye { amount } => {
                let (cx, cy, r) = (
                    width as f32 / 2.0,
                    height as f32 / 2.0,
                    (width.min(height) as f32 / 2.0).max(1.0),
                );
                remap(pixels, width, height, |x, y| {
                    let (dx, dy) = ((x - cx) / r, (y - cy) / r);
                    let d = dx.hypot(dy);
                    let scale = 1.0 - amount.clamp(0.0, 1.0) * 0.5 * (1.0 - d * d).max(0.0);
                    (cx + dx * scale * r, cy + dy * scale * r)
                });
            }
            Self::Glow {
                radius,
                strength,
                rgb,
            } => {
                let soft = blurred_values::<S>(&alphas(pixels), width, height, radius.max(0.5));
                for (pixel, glow) in pixels.as_chunks_mut::<4>().0.iter_mut().zip(soft) {
                    // The light spreads round the drawing and brightens it
                    // a little too.
                    let light = (glow * strength * 1.8).clamp(0.0, 1.0);
                    under(pixel, rgb, light);
                    for (channel, value) in pixel.iter_mut().take(3).zip(rgb) {
                        let (a, b) = (channel.unit(), f32::from(value) / 255.0);
                        let screen = 1.0 - (1.0 - a) * (1.0 - b * light * 0.1);
                        *channel = S::round(screen * 255.0);
                    }
                }
            }
            Self::DropShadow {
                dx,
                dy,
                blur: soft,
                opacity,
                rgb,
            } => {
                let alpha = alphas(pixels);
                // The drawing's shape moved, then softened.
                let mut moved = vec![0.0; alpha.len()];
                for y in 0..height {
                    for x in 0..width {
                        let (sx, sy) = (x as f32 - dx, y as f32 - dy);
                        if sx < 0.0 || sy < 0.0 || sx >= width as f32 || sy >= height as f32 {
                            continue;
                        }
                        moved[(y * width + x) as usize] =
                            alpha[(sy as u32 * width + sx as u32) as usize];
                    }
                }
                let shadow = if soft > 0.25 {
                    blurred_values::<S>(&moved, width, height, soft)
                } else {
                    moved
                };
                for (pixel, shade) in pixels.as_chunks_mut::<4>().0.iter_mut().zip(shadow) {
                    under(pixel, rgb, (shade * opacity).clamp(0.0, 1.0));
                }
            }
            Self::Inflate { size, depth } => {
                // The shape's height: its alpha softened, so it rises from
                // the edge to a plateau.
                let height_map = blurred_values::<S>(&alphas(pixels), width, height, size.max(0.5));
                let at = |x: u32, y: u32| height_map[(y * width + x) as usize];
                let gain = depth.clamp(0.0, 1.0) * size.max(0.5) * 0.55;
                for y in 0..height {
                    for x in 0..width {
                        let index = ((y * width + x) * 4) as usize;
                        if pixels[index + 3] == S::ZERO {
                            continue;
                        }
                        let gx = at((x + 1).min(width - 1), y) - at(x.saturating_sub(1), y);
                        let gy = at(x, (y + 1).min(height - 1)) - at(x, y.saturating_sub(1));
                        // Lit from the top left: slopes facing it lighten.
                        let shade =
                            ((gx + gy) * std::f32::consts::FRAC_1_SQRT_2 * gain).clamp(-0.8, 0.8);
                        for channel in &mut pixels[index..index + 3] {
                            let value = channel.level();
                            let lit = if shade > 0.0 {
                                value + (255.0 - value) * shade
                            } else {
                                value * (1.0 + shade)
                            };
                            *channel = S::round(lit);
                        }
                    }
                }
            }
            Self::Aberration { shift } => {
                let source = pixels.to_vec();
                let sampler = Sampler {
                    source: &source,
                    width,
                    height,
                };
                let (cx, cy) = (width as f32 / 2.0, height as f32 / 2.0);
                let reach = cx.hypot(cy).max(1.0);
                by_rows(pixels, width as usize * 4, |y, row| {
                    let py = y as f32 + 0.5;
                    for (x, pixel) in row.as_chunks_mut::<4>().0.iter_mut().enumerate() {
                        let px = x as f32 + 0.5;
                        let (dx, dy) = ((px - cx) / reach, (py - cy) / reach);
                        pixel[0] = sampler.at(px + dx * shift, py + dy * shift)[0];
                        pixel[2] = sampler.at(px - dx * shift, py - dy * shift)[2];
                    }
                });
            }
            Self::Retro { amount } => {
                let a = amount.clamp(0.0, 1.0);
                let (cx, cy) = (width as f32 / 2.0, height as f32 / 2.0);
                let reach = cx.hypot(cy).max(1.0);
                for y in 0..height {
                    for x in 0..width {
                        let at = ((y * width + x) * 4) as usize;
                        let [r, g, b] =
                            [pixels[at], pixels[at + 1], pixels[at + 2]].map(Depth::unit);
                        let l = 0.299 * r + 0.587 * g + 0.114 * b;
                        // Toward sepia, faded, darker at the edges, grainy.
                        let sepia = [l * 1.07 + 0.08, l * 0.95 + 0.03, l * 0.75];
                        let fade = 0.12 * a;
                        let edge = ((x as f32 + 0.5 - cx).hypot(y as f32 + 0.5 - cy) / reach)
                            .powi(2)
                            * 0.45
                            * a;
                        let grain = (noise2(x as f32 * 0.9, y as f32 * 0.9, 7) - 0.5) * 0.12 * a;
                        let out = [r, g, b].into_iter().zip(sepia).map(|(c, s)| {
                            ((c + (s - c) * a) * (1.0 - fade) + fade - edge + grain).clamp(0.0, 1.0)
                        });
                        for (channel, value) in out.enumerate() {
                            pixels[at + channel] = S::round(value * 255.0);
                        }
                    }
                }
            }
            Self::PerlinNoise {
                scale,
                amplitude,
                attenuation,
                repetition,
                offset,
            } => {
                let scale = scale.max(1.0);
                for y in 0..height {
                    for x in 0..width {
                        let n = layered_noise(
                            (x as f32 + offset[0]) / scale,
                            (y as f32 + offset[1]) / scale,
                            repetition.clamp(1, 8),
                            attenuation.clamp(0.0, 1.0),
                        );
                        let value = (((n - 0.5) * amplitude.max(0.0)) + 0.5).clamp(0.0, 1.0);
                        let gray = S::round(value * 255.0);
                        pixels[((y * width + x) * 4) as usize..][..4].copy_from_slice(&[
                            gray,
                            gray,
                            gray,
                            S::FULL,
                        ]);
                    }
                }
            }
            Self::Clouds { from, to } => {
                let scale = (width.max(height) as f32 / 4.0).max(8.0);
                for y in 0..height {
                    for x in 0..width {
                        let t = fbm(x as f32 / scale, y as f32 / scale, 6).clamp(0.0, 1.0);
                        let mix = |a: u8, b: u8| {
                            S::round(f32::from(a) + (f32::from(b) - f32::from(a)) * t)
                        };
                        pixels[((y * width + x) * 4) as usize..][..4].copy_from_slice(&[
                            mix(from[0], to[0]),
                            mix(from[1], to[1]),
                            mix(from[2], to[2]),
                            S::FULL,
                        ]);
                    }
                }
            }
            Self::Unsharp {
                radius,
                amount,
                threshold,
            } => {
                let mut soft = pixels.to_vec();
                blur(&mut soft, width, height, radius.max(0.5));
                let limit = threshold.clamp(0.0, 1.0) * 255.0;
                let stride = width as usize * 4;
                by_rows(pixels, stride, |y, row| {
                    let soft = &soft[y * stride..][..stride];
                    for (index, (pixel, soft)) in row.iter_mut().zip(soft).enumerate() {
                        if index % 4 == 3 {
                            continue;
                        }
                        let difference = pixel.level() - soft.level();
                        if difference.abs() >= limit {
                            *pixel = S::round(pixel.level() + difference * amount);
                        }
                    }
                });
            }
            Self::ToneCurve {
                rgb,
                red,
                green,
                blue,
                ..
            } => {
                // A table per channel: the curves run once per value, not
                // once per pixel.
                let table = |curve: &sue_model::Response| -> Vec<S> {
                    (0..=S::FULL.raw())
                        .map(|value| S::of_unit(curve.eval(rgb.eval(S::of_raw(value).unit()))))
                        .collect()
                };
                let tables = [table(&red), table(&green), table(&blue)];
                for pixel in pixels.as_chunks_mut::<4>().0 {
                    for (channel, table) in pixel.iter_mut().zip(&tables) {
                        *channel = table[channel.raw() as usize];
                    }
                }
            }
            Self::FocusLines {
                count,
                gap,
                width: line,
                jitter,
                seed,
                rgb,
            } => S::on_bytes(pixels, |pixels| {
                crate::manga::focus_lines(
                    pixels,
                    width,
                    height,
                    [width as f32 / 2.0, height as f32 / 2.0],
                    count,
                    gap,
                    line,
                    jitter,
                    seed,
                    rgb,
                )
            }),
            Self::SpeedLines {
                count,
                angle,
                width: line,
                jitter,
                seed,
                rgb,
            } => S::on_bytes(pixels, |pixels| {
                crate::manga::speed_lines(
                    pixels, width, height, count, angle, line, jitter, seed, rgb,
                )
            }),
            Self::Tone {
                density,
                cell,
                angle,
                rgb,
            } => S::on_bytes(pixels, |pixels| {
                crate::manga::tone(pixels, width, height, density, cell, angle, rgb);
            }),
            _ => by_rows(pixels, width as usize * 4, |y, row| {
                for (x, pixel) in row.as_chunks_mut::<4>().0.iter_mut().enumerate() {
                    *pixel = self.point(*pixel, x as u32, y as u32);
                }
            }),
        }
        if let (Some(selection), Some(original)) = (selection, original) {
            let stride = width as usize * 4;
            by_rows(pixels, stride, |y, row| {
                let original = &original[y * stride..][..stride];
                for x in 0..width as usize {
                    let (px, py) = (x as i64 + offset[0], y as i64 + offset[1]);
                    let cover = if px < 0 || py < 0 {
                        0.0
                    } else {
                        selection.at(px as u32, py as u32)
                    };
                    if cover >= 1.0 {
                        continue;
                    }
                    for channel in x * 4..x * 4 + 4 {
                        let (old, new) = (original[channel].level(), row[channel].level());
                        row[channel] = S::round(old + (new - old) * cover);
                    }
                }
            });
        }
    }

    /// A correction as text, for a correction layer's setting; `None` for
    /// filters that are not corrections.
    #[must_use]
    pub fn to_text(&self) -> Option<String> {
        let hex = |[r, g, b]: [u8; 3]| format!("{r:02x}{g:02x}{b:02x}");
        Some(match *self {
            Self::BrightnessContrast {
                brightness,
                contrast,
            } => format!("brightness:{brightness},{contrast}"),
            Self::HueSaturation {
                hue,
                saturation,
                luminosity,
            } => format!("hue:{hue},{saturation},{luminosity}"),
            Self::Levels {
                black,
                white,
                gamma,
                out_black,
                out_white,
            } => {
                format!("levels:{black},{white},{gamma},{out_black},{out_white}")
            }
            Self::ToneCurve {
                rgb,
                red,
                green,
                blue,
                ..
            } => format!("curve:{rgb}|{red}|{green}|{blue}"),
            Self::ColorBalance { shifts, .. } => {
                let values: Vec<String> =
                    shifts.iter().flatten().map(ToString::to_string).collect();
                format!("balance:{}", values.join(","))
            }
            Self::Invert => "invert".to_owned(),
            Self::Posterize { levels } => format!("posterize:{levels}"),
            Self::Binarize { threshold } => format!("binarize:{threshold}"),
            Self::GradientMap { from, to } => format!("gradient:{},{}", hex(from), hex(to)),
            Self::Gradient { map } => format!("gradient:{}", map.to_text()),
            Self::ChannelLevels { sets, .. } => {
                let sets: Vec<String> = sets
                    .iter()
                    .map(|set| {
                        set.iter()
                            .map(ToString::to_string)
                            .collect::<Vec<_>>()
                            .join(",")
                    })
                    .collect();
                format!("levels:{}", sets.join("|"))
            }
            _ => return None,
        })
    }

    /// A correction read back from [`Self::to_text`].
    #[must_use]
    pub fn from_text(text: &str) -> Option<Self> {
        let (kind, values) = text.split_once(':').unwrap_or((text, ""));
        let numbers: Vec<f32> = values
            .split(',')
            .filter_map(|value| value.trim().parse().ok())
            .collect();
        let hex = |value: &str| -> Option<[u8; 3]> {
            let value = value.trim();
            let byte = |at: usize| u8::from_str_radix(value.get(at..at + 2)?, 16).ok();
            Some([byte(0)?, byte(2)?, byte(4)?])
        };
        // The forms that grew: Level Correction with its channels, and
        // Gradient Map with stops (both hold a `|`).
        if kind == "levels" && values.contains('|') {
            let mut sets = [LEVELS_SAME; 4];
            let mut read = 0;
            for (set, text) in sets.iter_mut().zip(values.split('|')) {
                let numbers: Vec<f32> = text
                    .split(',')
                    .filter_map(|value| value.trim().parse().ok())
                    .collect();
                *set = numbers.as_slice().try_into().ok()?;
                read += 1;
            }
            return (read == 4).then_some(Self::ChannelLevels { sets, channel: 0 });
        }
        if kind == "gradient" && values.contains('|') {
            return crate::gradient_map::GradientMap::from_text(values)
                .map(|map| Self::Gradient { map });
        }
        Some(match (kind, numbers.as_slice()) {
            ("brightness", &[brightness, contrast]) => Self::BrightnessContrast {
                brightness,
                contrast,
            },
            ("hue", &[hue, saturation, luminosity]) => Self::HueSaturation {
                hue,
                saturation,
                luminosity,
            },
            ("levels", &[black, white, gamma, out_black, out_white]) => Self::Levels {
                black,
                white,
                gamma,
                out_black,
                out_white,
            },
            ("curve", _) => {
                let curves: Vec<sue_model::Response> = values
                    .split('|')
                    .filter_map(|curve| curve.parse().ok())
                    .collect();
                let [rgb, red, green, blue] = curves.as_slice() else {
                    return None;
                };
                Self::ToneCurve {
                    rgb: *rgb,
                    red: *red,
                    green: *green,
                    blue: *blue,
                    channel: 0,
                }
            }
            ("balance", values) if values.len() == 9 => {
                let mut shifts = [[0.0; 3]; 3];
                for (index, value) in values.iter().enumerate() {
                    shifts[index / 3][index % 3] = *value;
                }
                Self::ColorBalance { shifts, range: 1 }
            }
            ("invert", _) => Self::Invert,
            ("posterize", &[levels]) => Self::Posterize {
                levels: levels as u32,
            },
            ("binarize", &[threshold]) => Self::Binarize { threshold },
            ("gradient", _) => {
                let (from, to) = values.split_once(',')?;
                Self::GradientMap {
                    from: hex(from)?,
                    to: hex(to)?,
                }
            }
            _ => return None,
        })
    }

    /// `true` for corrections that change each channel on its own, so a
    /// table of 256 values a channel stands for them.
    #[must_use]
    pub const fn per_channel(&self) -> bool {
        matches!(
            self,
            Self::ToneCurve { .. }
                | Self::Levels { .. }
                | Self::ChannelLevels { .. }
                | Self::Invert
                | Self::Posterize { .. }
                | Self::BrightnessContrast { .. }
        )
    }

    /// The operation on one pixel, straight RGBA (for the per-pixel
    /// filters).
    pub(crate) fn point<S: Depth>(&self, [r, g, b, a]: [S; 4], x: u32, y: u32) -> [S; 4] {
        let out = self.at_point([r.unit(), g.unit(), b.unit(), a.unit()], x, y);
        let alpha = match self {
            Self::BrightnessToOpacity { .. } => S::of_unit(out[3]),
            _ => a,
        };
        [
            S::of_unit(out[0]),
            S::of_unit(out[1]),
            S::of_unit(out[2]),
            alpha,
        ]
    }

    /// [`Self::point`] on values of 0 to 1. The colors it gives may lie
    /// outside.
    pub(crate) fn at_point(&self, [r, g, b, a]: [f32; 4], x: u32, y: u32) -> [f32; 4] {
        let unit = |value: u8| f32::from(value) / 255.0;
        let rgb = [r, g, b];
        let out = match *self {
            Self::Invert => rgb.map(|value| 1.0 - value),
            Self::BrightnessContrast {
                brightness,
                contrast,
            } => sue_io::picture_ops::brightness_contrast(rgb, brightness, contrast),
            Self::HueSaturation {
                hue,
                saturation,
                luminosity,
            } => {
                let turned = sue_io::picture_ops::hue_saturation(rgb, hue, saturation);
                if luminosity >= 0.0 {
                    turned.map(|value| value + (1.0 - value) * luminosity)
                } else {
                    turned.map(|value| value * (1.0 + luminosity))
                }
            }
            Self::Posterize { levels } => {
                let steps = levels.clamp(2, 32) as f32 - 1.0;
                rgb.map(|value| (value * steps).round() / steps)
            }
            Self::Binarize { threshold } => {
                let luma = 0.299 * rgb[0] + 0.587 * rgb[1] + 0.114 * rgb[2];
                [if luma >= threshold { 1.0 } else { 0.0 }; 3]
            }
            Self::Noise { amount } => {
                let mut h = x.wrapping_mul(0x27D4_EB2D) ^ y.wrapping_mul(0x1656_67B1);
                h ^= h >> 15;
                h = h.wrapping_mul(0x85EB_CA77);
                h ^= h >> 13;
                let grain = ((h & 0xFFFF) as f32 / 65_535.0 - 0.5) * amount;
                rgb.map(|value| value + grain)
            }
            Self::Recolor { rgb } => {
                return [unit(rgb[0]), unit(rgb[1]), unit(rgb[2]), a];
            }
            Self::ToneCurve {
                rgb: all,
                red,
                green,
                blue,
                ..
            } => [
                red.eval(all.eval(rgb[0])),
                green.eval(all.eval(rgb[1])),
                blue.eval(all.eval(rgb[2])),
            ],
            Self::Levels {
                black,
                white,
                gamma,
                out_black,
                out_white,
            } => rgb.map(|value| {
                let t = ((value - black) / (white - black).max(1e-4)).clamp(0.0, 1.0);
                out_black + (out_white - out_black) * t.powf(1.0 / gamma.max(0.01))
            }),
            Self::ColorBalance { shifts, .. } => {
                let light = 0.299 * rgb[0] + 0.587 * rgb[1] + 0.114 * rgb[2];
                let shadow = (1.0 - light).powi(2);
                let highlight = light.powi(2);
                let middle = (1.0 - shadow - highlight).max(0.0);
                let weights = [shadow, middle, highlight];
                let mut out = rgb;
                for (range, weight) in weights.iter().enumerate() {
                    for channel in 0..3 {
                        out[channel] += shifts[range][channel] * weight * 0.5;
                    }
                }
                out
            }
            Self::ChannelLevels { sets, .. } => {
                let all = rgb.map(|value| level(value, sets[0]));
                [0, 1, 2].map(|channel| level(all[channel], sets[channel + 1]))
            }
            Self::Gradient { map } => {
                let light = 0.299 * rgb[0] + 0.587 * rgb[1] + 0.114 * rgb[2];
                let [r, g, b, cover] = map.at(light);
                [r, g, b]
                    .into_iter()
                    .zip(rgb)
                    .map(|(new, old)| old + (new - old) * cover)
                    .collect::<Vec<_>>()
                    .try_into()
                    .unwrap_or(rgb)
            }
            Self::GradientMap { from, to } => {
                let light = 0.299 * rgb[0] + 0.587 * rgb[1] + 0.114 * rgb[2];
                [0, 1, 2].map(|channel| {
                    let (low, high) = (unit(from[channel]), unit(to[channel]));
                    low + (high - low) * light
                })
            }
            Self::BrightnessToOpacity { rgb: color } => {
                let luma = 0.299 * rgb[0] + 0.587 * rgb[1] + 0.114 * rgb[2];
                return [
                    unit(color[0]),
                    unit(color[1]),
                    unit(color[2]),
                    a * (1.0 - luma),
                ];
            }
            Self::GaussianBlur { .. }
            | Self::Sharpen { .. }
            | Self::Mosaic { .. }
            | Self::LineExtraction { .. }
            | Self::MotionBlur { .. }
            | Self::RadialBlur { .. }
            | Self::ZoomBlur { .. }
            | Self::Smooth
            | Self::Dust { .. }
            | Self::LineWidth { .. }
            | Self::Wave { .. }
            | Self::Pinch { .. }
            | Self::Polar { .. }
            | Self::Ripple { .. }
            | Self::Fisheye { .. }
            | Self::Twirl { .. }
            | Self::ZigZag { .. }
            | Self::Crystallize { .. }
            | Self::LensBlur { .. }
            | Self::SmartSmooth { .. }
            | Self::Quick { .. }
            | Self::JpegNoise { .. }
            | Self::Aberration { .. }
            | Self::Glow { .. }
            | Self::DropShadow { .. }
            | Self::Inflate { .. }
            | Self::Retro { .. }
            | Self::PerlinNoise { .. }
            | Self::Clouds { .. }
            | Self::Unsharp { .. }
            | Self::FocusLines { .. }
            | Self::SpeedLines { .. }
            | Self::Tone { .. }
            | Self::CurvedSurface { .. }
            | Self::Outline(_)
            | Self::Reduce(_)
            | Self::ReplaceColor { .. }
            | Self::Artistic { .. } => rgb,
        };
        [out[0], out[1], out[2], a]
    }
}

/// Runs `work(y, row)` over each `stride`-long row of `buffer`, the rows
/// spread over the cores when there are many pixels. Each row is worked
/// as it would be alone, so the result is the same however it is split.
pub(crate) fn by_rows<T: Send>(
    buffer: &mut [T],
    stride: usize,
    work: impl Fn(usize, &mut [T]) + Sync,
) {
    if stride == 0 {
        return;
    }
    let rows = buffer.len() / stride;
    let threads = if buffer.len() < 1 << 18 {
        1
    } else {
        crate::composite::workers().clamp(1, 64).min(rows)
    };
    if threads <= 1 {
        for (y, row) in buffer.chunks_mut(stride).enumerate() {
            work(y, row);
        }
        return;
    }
    // Bands of a few rows handed out in turn, so a slow part of the
    // layer does not keep one thread busy while the others wait.
    let band = rows.div_ceil(threads * 8).max(1);
    let bands = std::sync::Mutex::new(buffer.chunks_mut(band * stride).enumerate());
    std::thread::scope(|scope| {
        for _ in 0..threads {
            scope.spawn(|| {
                loop {
                    let next = bands
                        .lock()
                        .unwrap_or_else(std::sync::PoisonError::into_inner)
                        .next();
                    let Some((index, chunk)) = next else {
                        break;
                    };
                    for (offset, row) in chunk.chunks_mut(stride).enumerate() {
                        work(index * band + offset, row);
                    }
                }
            });
        }
    });
}

/// `warp::sample` for a pixel loop: the same arithmetic in the same order
/// (so the same bytes), with each alpha's fraction looked up.
struct Sampler<'a, S> {
    source: &'a [S],
    width: u32,
    height: u32,
}

impl<S: Depth> Sampler<'_, S> {
    /// Adds the premultiplied pixel at a place to `sum`, not rounded.
    #[inline]
    fn add(&self, x: f32, y: f32, sum: &mut [f32; 4]) {
        let (x, y) = (x - 0.5, y - 0.5);
        // The whole pixel below, without the library's floor.
        let floor = |v: f32| {
            let whole = v as i32;
            whole - i32::from(whole as f32 > v)
        };
        let (left, top) = (floor(x), floor(y));
        let (fx, fy) = (x - left as f32, y - top as f32);
        let (w, h) = (self.width as i32, self.height as i32);
        let mut take = |index: usize, weight: f32| {
            let Some(&[r, g, b, a]) = self.source[index..].first_chunk::<4>() else {
                return;
            };
            let a = a.fraction() * weight;
            let pixel = [r.level() * a, g.level() * a, b.level() * a, a];
            for (sum, value) in sum.iter_mut().zip(pixel) {
                *sum += value;
            }
        };
        let (across, down) = ([1.0 - fx, fx], [1.0 - fy, fy]);
        if left >= 0 && top >= 0 && left < w - 1 && top < h - 1 {
            let row = w as usize * 4;
            let index = top as usize * row + left as usize * 4;
            take(index, across[0] * down[0]);
            take(index + 4, across[1] * down[0]);
            take(index + row, across[0] * down[1]);
            take(index + row + 4, across[1] * down[1]);
            return;
        }
        for (dy, down) in down.into_iter().enumerate() {
            for (dx, across) in across.into_iter().enumerate() {
                let (px, py) = (left + dx as i32, top + dy as i32);
                if px >= 0 && py >= 0 && px < w && py < h {
                    take((py as usize * w as usize + px as usize) * 4, across * down);
                }
            }
        }
    }

    fn at(&self, x: f32, y: f32) -> [S; 4] {
        let (x, y) = (x - 0.5, y - 0.5);
        let (x0, y0) = (x.floor(), y.floor());
        let (fx, fy) = (x - x0, y - y0);
        let mut sum = [0.0_f32; 3];
        let mut alpha = 0.0_f32;
        let (bx, by) = (x0 as i64, y0 as i64);
        let (w, h) = (i64::from(self.width), i64::from(self.height));
        let corners = [
            (0, 0, (1.0 - fx) * (1.0 - fy)),
            (1, 0, fx * (1.0 - fy)),
            (0, 1, (1.0 - fx) * fy),
            (1, 1, fx * fy),
        ];
        let mut add = |index: usize, weight: f32| {
            let pixel = &self.source[index..index + 4];
            let a = pixel[3].fraction() * weight;
            sum[0] += pixel[0].level() * a;
            sum[1] += pixel[1].level() * a;
            sum[2] += pixel[2].level() * a;
            alpha += a;
        };
        if bx >= 0 && by >= 0 && bx < w - 1 && by < h - 1 {
            // All four inside: a corner of no weight adds nothing (its
            // share is +0), so none need skipping.
            let row = (w * 4) as usize;
            let index = ((by * w + bx) * 4) as usize;
            add(index, corners[0].2);
            add(index + 4, corners[1].2);
            add(index + row, corners[2].2);
            add(index + row + 4, corners[3].2);
        } else {
            for (dx, dy, weight) in corners {
                let (px, py) = (bx + dx, by + dy);
                if weight <= 0.0 || px < 0 || py < 0 || px >= w || py >= h {
                    continue;
                }
                add(((py * w + px) * 4) as usize, weight);
            }
        }
        if alpha <= 1e-6 {
            return [S::ZERO; 4];
        }
        [
            S::round(sum[0] / alpha),
            S::round(sum[1] / alpha),
            S::round(sum[2] / alpha),
            S::round(alpha * 255.0),
        ]
    }
}

/// `pixels` drawn again from where `from(x, y)` (picture pixel centers)
/// says each one looks, bilinear.
fn remap<S: Depth>(
    pixels: &mut [S],
    width: u32,
    height: u32,
    from: impl Fn(f32, f32) -> (f32, f32) + Sync,
) {
    let source = pixels.to_vec();
    let sampler = Sampler {
        source: &source,
        width,
        height,
    };
    by_rows(pixels, width as usize * 4, |y, row| {
        for (x, pixel) in row.as_chunks_mut::<4>().0.iter_mut().enumerate() {
            let (sx, sy) = from(x as f32 + 0.5, y as f32 + 0.5);
            let inside = sx >= 0.0 && sy >= 0.0 && sx <= width as f32 && sy <= height as f32;
            *pixel = if inside {
                sampler.at(sx, sy)
            } else {
                [S::ZERO; 4]
            };
        }
    });
}

/// What each step of the directional blurs needs, for `t` from -1 to 1
/// in `steps` steps each way.
fn along_steps<T>(steps: i32, each: impl Fn(f32) -> T) -> Vec<T> {
    let steps = steps.max(1);
    (-steps..=steps)
        .map(|step| each(step as f32 / steps as f32))
        .collect()
}

/// Pixels of a row done together, so what they add up stays close by.
const TOGETHER: usize = 128;

/// Each pixel the average (premultiplied) of `count` samples at `at(x,
/// y, step)` (the directional blurs). The samples are added up as they
/// are and rounded once, at the end.
fn along<S: Depth>(
    pixels: &mut [S],
    width: u32,
    height: u32,
    count: usize,
    at: impl Fn(f32, f32, usize) -> (f32, f32) + Sync,
) {
    let source = pixels.to_vec();
    let sampler = Sampler {
        source: &source,
        width,
        height,
    };
    let total = count as f32;
    by_rows(pixels, width as usize * 4, |y, row| {
        let py = y as f32 + 0.5;
        for (group, part) in row.as_chunks_mut::<4>().0.chunks_mut(TOGETHER).enumerate() {
            let first = group * TOGETHER;
            let mut sums = [[0.0_f32; 4]; TOGETHER];
            for step in 0..count {
                for (x, sum) in sums[..part.len()].iter_mut().enumerate() {
                    let (sx, sy) = at((first + x) as f32 + 0.5, py, step);
                    sampler.add(sx, sy, sum);
                }
            }
            for (pixel, sum) in part.iter_mut().zip(&sums) {
                if sum[3] > 0.0 {
                    for channel in 0..3 {
                        pixel[channel] = S::near(sum[channel] / sum[3]);
                    }
                }
                pixel[3] = S::near(sum[3] / total * 255.0);
            }
        }
    });
}

/// Lines `by` pixels thicker (or, below 0, thinner): the layer's alpha
/// grown or drawn in round, new pixels taking the color of the lines.
fn line_width<S: Depth>(pixels: &mut [S], width: u32, height: u32, by: f32) {
    let alpha = |inverted: bool| {
        let values: Vec<f32> = pixels
            .chunks(4)
            .map(|p| {
                let a = p[3].unit();
                if inverted { 1.0 - a } else { a }
            })
            .collect();
        move |x: i64, y: i64| {
            if x < 0 || y < 0 || x >= i64::from(width) || y >= i64::from(height) {
                if inverted { 1.0 } else { 0.0 }
            } else {
                values[(y as u32 * width + x as u32) as usize]
            }
        }
    };
    if by >= 0.0 {
        // The color of the lines: the average of the opaque pixels.
        let (mut sum, mut count) = ([0.0_f32; 3], 0.0_f32);
        for p in pixels.chunks(4).filter(|p| p[3].level() > 128.0) {
            for channel in 0..3 {
                sum[channel] += p[channel].level();
            }
            count += 1.0;
        }
        let ink = sum.map(|value| S::round(value / count.max(1.0)));
        let grown = crate::effects::Edge::build(alpha(false), [0, 0, width, height], by);
        for (index, pixel) in pixels.chunks_mut(4).enumerate() {
            let cover = S::round(grown.at(index as u32 % width, index as u32 / width) * 255.0);
            if cover > pixel[3] {
                if pixel[3] == S::ZERO {
                    pixel[..3].copy_from_slice(&ink);
                }
                pixel[3] = cover;
            }
        }
    } else {
        let gaps = crate::effects::Edge::build(alpha(true), [0, 0, width, height], -by);
        for (index, pixel) in pixels.chunks_mut(4).enumerate() {
            let keep = 1.0 - gaps.at(index as u32 % width, index as u32 / width);
            pixel[3] = S::round(pixel[3].level() * keep);
        }
    }
}

/// A steady value from 0 to 1 for a lattice point.
fn noise2(x: f32, y: f32, salt: u32) -> f32 {
    let mut h = (x.floor() as i32 as u32).wrapping_mul(0x8DA6_B343)
        ^ (y.floor() as i32 as u32).wrapping_mul(0xD816_3841)
        ^ salt.wrapping_mul(0xCB1A_B31F);
    h ^= h >> 13;
    h = h.wrapping_mul(0x5BD1_E995);
    h ^= h >> 15;
    (h & 0xFFFF) as f32 / 65_535.0
}

/// Smooth value noise at `(x, y)`, 0 to 1.
fn smooth_noise(x: f32, y: f32, salt: u32) -> f32 {
    let (x0, y0) = (x.floor(), y.floor());
    let (fx, fy) = (x - x0, y - y0);
    let ease = |t: f32| t * t * t * (t * (t * 6.0 - 15.0) + 10.0);
    let (u, v) = (ease(fx), ease(fy));
    let corner = |dx: f32, dy: f32| noise2(x0 + dx, y0 + dy, salt);
    let top = corner(0.0, 0.0) + (corner(1.0, 0.0) - corner(0.0, 0.0)) * u;
    let bottom = corner(0.0, 1.0) + (corner(1.0, 1.0) - corner(0.0, 1.0)) * u;
    top + (bottom - top) * v
}

/// Layers of smooth noise, each half the size and strength of the last.
fn fbm(x: f32, y: f32, octaves: u32) -> f32 {
    let (mut sum, mut weight, mut total, mut scale) = (0.0, 1.0, 0.0, 1.0);
    for octave in 0..octaves {
        sum += smooth_noise(x * scale, y * scale, octave) * weight;
        total += weight;
        weight *= 0.5;
        scale *= 2.0;
    }
    sum / total
}

/// Layers of smooth noise for Perlin Noise: `octaves` of them, each twice
/// as fine as the last and `keep` as strong.
fn layered_noise(x: f32, y: f32, octaves: u32, keep: f32) -> f32 {
    let (mut sum, mut weight, mut total, mut scale) = (0.0, 1.0, 0.0, 1.0);
    for octave in 0..octaves {
        sum += smooth_noise(x * scale, y * scale, octave) * weight;
        total += weight;
        weight *= keep;
        scale *= 2.0;
    }
    if total <= 0.0 { 0.5 } else { sum / total }
}

/// Artistic's settings, as [`Filter::Artistic`] holds them.
struct Artistic {
    process: u8,
    thickness: f32,
    simplicity: f32,
    density: f32,
    line_opacity: f32,
    antialias: bool,
    blending: f32,
    color_blur: f32,
    colors: u32,
}

/// Artistic: flat colors (blurred, then fewer tones, mixed with the
/// original by `blending`) under drawn lines (Line Extraction's edges,
/// thickened, their softness and opacity as set).
fn artistic<S: Depth>(pixels: &mut [S], width: u32, height: u32, settings: &Artistic) {
    let original = pixels.to_vec();
    let lines = settings.process != 2;
    let colors = settings.process != 1;
    let mut ink = original.clone();
    if lines {
        let smooth = 0.6 + settings.simplicity.clamp(0.0, 1.0) * 4.0;
        extract_lines(
            &mut ink,
            width,
            height,
            settings.density.clamp(0.0, 1.0),
            0.0,
            smooth,
        );
        let grow = settings.thickness - 1.0;
        if grow.abs() > 0.05 {
            line_width(&mut ink, width, height, grow);
        }
        for pixel in ink.as_chunks_mut::<4>().0 {
            let mut alpha = pixel[3].unit();
            if !settings.antialias {
                alpha = if alpha >= 0.5 { 1.0 } else { 0.0 };
            }
            pixel[3] = S::round(alpha * settings.line_opacity.clamp(0.0, 1.0) * 255.0);
        }
    }
    if colors {
        if settings.color_blur > 0.05 {
            blur(pixels, width, height, settings.color_blur);
        }
        let steps = settings.colors.clamp(2, 32) as f32 - 1.0;
        let keep = settings.blending.clamp(0.0, 1.0);
        for (pixel, old) in pixels
            .as_chunks_mut::<4>()
            .0
            .iter_mut()
            .zip(original.as_chunks::<4>().0)
        {
            for channel in 0..3 {
                let value = pixel[channel].unit();
                let flat = (value * steps).round() / steps;
                let mixed = flat + (old[channel].unit() - flat) * keep;
                pixel[channel] = S::of_unit(mixed);
            }
            pixel[3] = old[3];
        }
    } else {
        // Lines only: on clear.
        pixels.fill(S::ZERO);
    }
    if lines {
        for (pixel, line) in pixels
            .as_chunks_mut::<4>()
            .0
            .iter_mut()
            .zip(ink.as_chunks::<4>().0)
        {
            let a = line[3].unit();
            if a <= 0.0 {
                continue;
            }
            let under = pixel[3].unit();
            let out = a + under * (1.0 - a);
            for channel in 0..3 {
                let mixed = line[channel].level() * a + pixel[channel].level() * under * (1.0 - a);
                pixel[channel] = S::round(mixed / out.max(1e-6));
            }
            pixel[3] = S::round(out * 255.0);
        }
    }
}

/// The brightness of each pixel over white, 0 to 1.
fn luma_over_white<S: Depth>(pixels: &[S]) -> Vec<f32> {
    pixels
        .chunks(4)
        .map(|p| {
            let a = p[3].unit();
            let l = (0.299 * p[0].level() + 0.587 * p[1].level() + 0.114 * p[2].level()) / 255.0;
            l * a + (1.0 - a)
        })
        .collect()
}

/// `values` (one a pixel) blurred by `radius`, through [`blur`].
/// Every pixel's alpha, 0 to 1.
fn alphas<S: Depth>(pixels: &[S]) -> Vec<f32> {
    pixels
        .as_chunks::<4>()
        .0
        .iter()
        .map(|pixel| pixel[3].unit())
        .collect()
}

/// `rgb` at `alpha` laid under `pixel` (straight alpha).
fn under<S: Depth>(pixel: &mut [S; 4], rgb: [u8; 3], alpha: f32) {
    let top = pixel[3].unit();
    let out = top + alpha * (1.0 - top);
    if out <= 0.0 {
        return;
    }
    for (channel, value) in pixel.iter_mut().take(3).zip(rgb) {
        let mixed = channel.level() * top + f32::from(value) * alpha * (1.0 - top);
        *channel = S::round(mixed / out);
    }
    pixel[3] = S::round(out * 255.0);
}

///
/// The gray blurred as [`blur`] blurs an opaque gray picture, one channel
/// instead of four alike: opaque, every channel is premultiplied by
/// exactly 1 and summed alone, so the bytes are the same.
fn blurred_values<S: Depth>(values: &[f32], width: u32, height: u32, radius: f32) -> Vec<f32> {
    let (w, h) = (width as usize, height as usize);
    let mut data = vec![[0.0_f32; 1]; values.len()];
    by_rows(&mut data, w, |y, row| {
        let line = &values[y * w..][..w];
        for (out, value) in row.iter_mut().zip(line) {
            *out = [S::of_unit(*value).level()];
        }
    });
    let mut scratch = vec![[0.0_f32; 1]; data.len()];
    let box_radius = box_radius_of(radius);
    for _ in 0..3 {
        box_pass(&data, &mut scratch, w, h, box_radius, true);
        box_pass(&scratch, &mut data, w, h, box_radius, false);
    }
    let mut out = vec![0.0_f32; values.len()];
    by_rows(&mut out, w, |y, row| {
        for (out, [value]) in row.iter_mut().zip(&data[y * w..][..w]) {
            *out = S::round(*value).unit();
        }
    });
    out
}

/// The radius of the three box blurs [`blur`] makes a Gaussian of.
fn box_radius_of(radius: f32) -> usize {
    ((radius * radius * 4.0 / 3.0 + 1.0).sqrt() / 2.0)
        .round()
        .max(1.0) as usize
}

/// How many pixels away [`blur_pixels`] still takes something in.
pub(crate) fn reach_of_blur(radius: f32) -> u32 {
    3 * box_radius_of(radius) as u32
}

/// Line Extraction: where the picture is darker than its surroundings (a
/// difference of a fine and a coarse gaussian), black line art on clear;
/// areas darker than `black` fill in.
fn extract_lines<S: Depth>(
    pixels: &mut [S],
    width: u32,
    height: u32,
    sensitivity: f32,
    black: f32,
    smooth: f32,
) {
    let luma = luma_over_white(pixels);
    let fine = blurred_values::<S>(&luma, width, height, smooth.max(0.5));
    let coarse = blurred_values::<S>(&luma, width, height, smooth.max(0.5) * 2.5 + 1.0);
    let gain = 4.0 + sensitivity.clamp(0.0, 1.0) * 40.0;
    for (index, pixel) in pixels.chunks_mut(4).enumerate() {
        let edge = ((coarse[index] - fine[index]) * gain - 0.15).clamp(0.0, 1.0);
        let dark = if luma[index] < black { 1.0 } else { 0.0 };
        let ink = edge.max(dark);
        let ink = ink * ink * (3.0 - 2.0 * ink);
        pixel.copy_from_slice(&[S::ZERO, S::ZERO, S::ZERO, S::round(ink * 255.0)]);
    }
}

/// Three box blurs approximate a gaussian; colors blur premultiplied so
/// transparent pixels do not darken the edges.
/// [`blur`] for the rest of the picture engine (Colorize softens with
/// it).
pub(crate) fn blur_pixels<S: Depth>(pixels: &mut [S], width: u32, height: u32, radius: f32) {
    blur(pixels, width, height, radius);
}

fn blur<S: Depth>(pixels: &mut [S], width: u32, height: u32, radius: f32) {
    let (w, h) = (width as usize, height as usize);
    let mut data = vec![[0.0_f32; 4]; w * h];
    {
        let pixels = &*pixels;
        by_rows(&mut data, w, |y, row| {
            let line = &pixels[y * w * 4..][..w * 4];
            for (value, p) in row.iter_mut().zip(line.as_chunks::<4>().0) {
                let alpha = p[3].unit();
                *value = [
                    p[0].level() * alpha,
                    p[1].level() * alpha,
                    p[2].level() * alpha,
                    p[3].level(),
                ];
            }
        });
    }
    let box_radius = box_radius_of(radius);
    let mut scratch = vec![[0.0_f32; 4]; data.len()];
    for _ in 0..3 {
        box_pass(&data, &mut scratch, w, h, box_radius, true);
        box_pass(&scratch, &mut data, w, h, box_radius, false);
    }
    by_rows(pixels, w * 4, |y, line| {
        let row = &data[y * w..][..w];
        for (pixel, value) in line.as_chunks_mut::<4>().0.iter_mut().zip(row) {
            let alpha = value[3] / 255.0;
            let color = |channel: f32| {
                if alpha > 0.0 {
                    S::round(channel / alpha)
                } else {
                    S::ZERO
                }
            };
            *pixel = [
                color(value[0]),
                color(value[1]),
                color(value[2]),
                S::round(value[3]),
            ];
        }
    });
}

/// One box blur along rows (`horizontal`) or columns, edges clamped,
/// through a running sum along each line. Lines are worked alone (rows
/// spread over the cores, columns in bands of their own), each in the
/// same order as ever, so the floats are the same however it is split.
fn box_pass<const N: usize>(
    source: &[[f32; N]],
    target: &mut [[f32; N]],
    width: usize,
    height: usize,
    radius: usize,
    horizontal: bool,
) {
    let span = (radius * 2 + 1) as f32;
    if horizontal {
        by_rows(target, width, |line, row| {
            let source = &source[line * width..][..width];
            let mut sum = [0.0_f32; N];
            for offset in 0..=radius * 2 {
                let at = offset.saturating_sub(radius).min(width - 1);
                for channel in 0..N {
                    sum[channel] += source[at][channel];
                }
            }
            for (at, out) in row.iter_mut().enumerate() {
                *out = sum.map(|value| value / span);
                let leaving = at.saturating_sub(radius);
                let entering = (at + radius + 1).min(width - 1);
                for channel in 0..N {
                    sum[channel] += source[entering][channel] - source[leaving][channel];
                }
            }
        });
        return;
    }
    // Columns: every column of a band at once, row after row.
    let threads = if width * height < 1 << 16 {
        1
    } else {
        crate::composite::workers().clamp(1, 64).min(width)
    };
    let per = width.div_ceil(threads);
    let bands: Vec<(usize, usize)> = (0..width)
        .step_by(per)
        .map(|from| (from, (from + per).min(width)))
        .collect();
    // Each band writes its own part of every row of `target` straight.
    let mut parts: Vec<Vec<&mut [[f32; N]]>> = bands.iter().map(|_| Vec::new()).collect();
    for row in target.chunks_mut(width) {
        let mut rest = row;
        for (part, (from, to)) in parts.iter_mut().zip(&bands) {
            let (mine, after) = rest.split_at_mut(to - from);
            part.push(mine);
            rest = after;
        }
    }
    let work = |(from, to): (usize, usize), rows: Vec<&mut [[f32; N]]>| {
        let band = to - from;
        let mut sums = vec![[0.0_f32; N]; band];
        for offset in 0..=radius * 2 {
            let at = offset.saturating_sub(radius).min(height - 1);
            let line = &source[at * width + from..][..band];
            for (sum, value) in sums.iter_mut().zip(line) {
                for channel in 0..N {
                    sum[channel] += value[channel];
                }
            }
        }
        for (at, row) in rows.into_iter().enumerate() {
            let leaving = &source[at.saturating_sub(radius) * width + from..][..band];
            let entering = &source[(at + radius + 1).min(height - 1) * width + from..][..band];
            for (index, sum) in sums.iter_mut().enumerate() {
                row[index] = sum.map(|value| value / span);
                for channel in 0..N {
                    sum[channel] += entering[index][channel] - leaving[index][channel];
                }
            }
        }
    };
    if bands.len() <= 1 {
        for (band, rows) in bands.into_iter().zip(parts) {
            work(band, rows);
        }
        return;
    }
    std::thread::scope(|scope| {
        for (band, rows) in bands.into_iter().zip(parts) {
            let work = &work;
            scope.spawn(move || work(band, rows));
        }
    });
}

/// Averages square blocks.
fn mosaic<S: Depth>(pixels: &mut [S], width: u32, height: u32, size: u32) {
    for by in (0..height).step_by(size as usize) {
        for bx in (0..width).step_by(size as usize) {
            let (x1, y1) = ((bx + size).min(width), (by + size).min(height));
            let mut sum = [0_u64; 4];
            let count = u64::from((x1 - bx) * (y1 - by));
            for y in by..y1 {
                for x in bx..x1 {
                    let at = ((y * width + x) * 4) as usize;
                    for channel in 0..4 {
                        sum[channel] += u64::from(pixels[at + channel].raw());
                    }
                }
            }
            let mean = sum.map(|value| S::of_raw((value / count.max(1)) as u32));
            for y in by..y1 {
                for x in bx..x1 {
                    let at = ((y * width + x) * 4) as usize;
                    pixels[at..at + 4].copy_from_slice(&mean);
                }
            }
        }
    }
}

/// Smart Smoothing. Each edge is blurred a little, then sharpened again
/// around half of the nearby peak, so a staircase becomes a smooth,
/// anti-aliased curve while a line keeps its thickness and darkness.
/// Layers with see-through parts smooth their coverage (new edge pixels
/// take the blurred color); opaque layers (ink on white) smooth each
/// color channel's darkness.
fn smart_smooth<S: Depth>(pixels: &mut [S], width: u32, height: u32, strength: f32) {
    let sigma = 0.8 + 2.2 * strength.clamp(0.0, 1.0);
    let reach = (sigma * 2.0).ceil() as usize;
    let (w, h) = (width as usize, height as usize);
    // The largest value within `reach` of each place, rows then columns
    // (rows spread over the cores; the largest is the same in any order).
    let nearby_peak = |field: &[f32]| -> Vec<f32> {
        let mut rows = vec![0.0_f32; field.len()];
        by_rows(&mut rows, w, |y, row| {
            let line = &field[y * w..][..w];
            for (x, out) in row.iter_mut().enumerate() {
                let (from, to) = (x.saturating_sub(reach), (x + reach + 1).min(w));
                *out = line[from..to].iter().copied().fold(0.0, f32::max);
            }
        });
        let mut peak = vec![0.0_f32; field.len()];
        by_rows(&mut peak, w, |y, row| {
            let (from, to) = (y.saturating_sub(reach), (y + reach + 1).min(h));
            for line in from..to {
                let line = &rows[line * w..][..w];
                for (out, value) in row.iter_mut().zip(line) {
                    *out = out.max(*value);
                }
            }
        });
        peak
    };
    // A value field smoothed: blurred, then cut again where the original
    // edge was. How thin the line is (its blurred peak against its own)
    // sets that level, so thin lines keep their width and every line its
    // darkness.
    let smooth_field = |field: &[f32]| -> Vec<f32> {
        let soft = blurred_values::<S>(field, width, height, sigma);
        let (soft_peak, own_peak) = (nearby_peak(&soft), nearby_peak(field));
        let mut out = vec![0.0_f32; field.len()];
        by_rows(&mut out, w, |y, row| {
            let at = y * w;
            for (x, out) in row.iter_mut().enumerate() {
                let (value, top, own) = (soft[at + x], soft_peak[at + x], own_peak[at + x]);
                if top <= 1e-3 || own <= 1e-3 {
                    continue;
                }
                let thin = (top / own).clamp(0.0, 1.0);
                let level = (-0.785 * thin * thin).exp();
                // A softer edge where there is room for one.
                let band = 0.3 * (1.0 - level) + 0.03;
                let t = ((value / top - level) / band + 0.5).clamp(0.0, 1.0);
                *out = own * t * t * (3.0 - 2.0 * t);
            }
        });
        out
    };
    let see_through = pixels
        .as_chunks::<4>()
        .0
        .iter()
        .any(|pixel| pixel[3] < S::of_byte(250));
    if see_through {
        let alpha: Vec<f32> = pixels
            .as_chunks::<4>()
            .0
            .iter()
            .map(|pixel| pixel[3].unit())
            .collect();
        let smoothed = smooth_field(&alpha);
        let mut colors = pixels.to_vec();
        blur(&mut colors, width, height, sigma);
        by_rows(pixels, w * 4, |y, row| {
            for (x, pixel) in row.as_chunks_mut::<4>().0.iter_mut().enumerate() {
                let index = y * w + x;
                if pixel[3] == S::ZERO {
                    pixel[..3].copy_from_slice(&colors[index * 4..index * 4 + 3]);
                }
                pixel[3] = S::round(smoothed[index] * 255.0);
            }
        });
    } else {
        for channel in 0..3 {
            let mut dark = vec![0.0_f32; w * h];
            {
                let pixels = &*pixels;
                by_rows(&mut dark, w, |y, row| {
                    let line = &pixels[y * w * 4..][..w * 4];
                    for (value, pixel) in row.iter_mut().zip(line.as_chunks::<4>().0) {
                        *value = 1.0 - pixel[channel].unit();
                    }
                });
            }
            let smoothed = smooth_field(&dark);
            by_rows(pixels, w * 4, |y, row| {
                let line = &smoothed[y * w..][..w];
                for (pixel, value) in row.as_chunks_mut::<4>().0.iter_mut().zip(line) {
                    pixel[channel] = S::round((1.0 - value) * 255.0);
                }
            });
        }
    }
}

/// Lens Blur: every pixel the average of the disc of `radius` around it,
/// row by row through a running sum of each row's span in the disc.
/// Whole numbers throughout, so however the rows are split the bytes
/// are the same.
fn lens_blur<S: Depth>(pixels: &mut [S], width: u32, height: u32, radius: u32) {
    let (w, h, r) = (width as i64, height as i64, i64::from(radius));
    // Each row's half width in the disc.
    let spans: Vec<i64> = (-r..=r)
        .map(|dy| (((r * r - dy * dy) as f64).sqrt()).floor() as i64)
        .collect();
    // Running sums along every row, per channel. A long row of 16 bits
    // may run past 32 of them, which cancels out in the differences.
    let stride = (w + 1) as usize;
    let mut sums = vec![[0_u32; 4]; stride * h as usize];
    {
        let source = &*pixels;
        by_rows(&mut sums, stride, |y, row| {
            let line = &source[y * w as usize * 4..][..w as usize * 4];
            for (x, pixel) in line.as_chunks::<4>().0.iter().enumerate() {
                let mut next = row[x];
                for channel in 0..4 {
                    next[channel] = next[channel].wrapping_add(pixel[channel].raw());
                }
                row[x + 1] = next;
            }
        });
    }
    by_rows(pixels, w as usize * 4, |y, row| {
        let y = y as i64;
        for (x, pixel) in row.as_chunks_mut::<4>().0.iter_mut().enumerate() {
            let x = x as i64;
            let mut total = [0_u32; 4];
            let mut count = 0_u32;
            for (index, dy) in (-r..=r).enumerate() {
                let line = y + dy;
                if line < 0 || line >= h {
                    continue;
                }
                let span = spans[index];
                let (from, to) = ((x - span).max(0), (x + span + 1).min(w));
                let base = line as usize * stride;
                let (a, b) = (sums[base + from as usize], sums[base + to as usize]);
                for channel in 0..4 {
                    total[channel] += b[channel].wrapping_sub(a[channel]);
                }
                count += (to - from) as u32;
            }
            for channel in 0..4 {
                pixel[channel] = S::of_raw(total[channel] / count.max(1));
            }
        }
    });
}

/// Remove JPEG Noise: each pixel moved toward its neighbours that are
/// close to it in color (the blocks and ringing), not across edges.
fn remove_jpeg_noise<S: Depth>(pixels: &mut [S], width: u32, height: u32, strength: f32) {
    let source = pixels.to_vec();
    let limit = 8.0 + 40.0 * strength;
    let (w, h) = (width as i64, height as i64);
    by_rows(pixels, width as usize * 4, |y, row| {
        let y = y as i64;
        for x in 0..w {
            let at = ((y * w + x) * 4) as usize;
            let mut total = [0.0_f32; 3];
            let mut weight = 0.0;
            for dy in -1..=1 {
                for dx in -1..=1 {
                    let (nx, ny) = (x + dx, y + dy);
                    if nx < 0 || ny < 0 || nx >= w || ny >= h {
                        continue;
                    }
                    let near = ((ny * w + nx) * 4) as usize;
                    let distance = (0..3)
                        .map(|channel| {
                            (source[near + channel].level() - source[at + channel].level()).abs()
                        })
                        .fold(0.0, f32::max);
                    if distance <= limit {
                        let k = 1.0 - distance / (limit + 1.0);
                        for channel in 0..3 {
                            total[channel] += source[near + channel].level() * k;
                        }
                        weight += k;
                    }
                }
            }
            for channel in 0..3 {
                let smooth = total[channel] / weight.max(1e-3);
                let was = source[at + channel].level();
                row[x as usize * 4 + channel] = S::round(was + (smooth - was) * strength);
            }
        }
    });
}

/// Crystallize: a scattered point in each `size` square, and every pixel
/// the color of the point nearest it.
fn crystallize<S: Depth>(pixels: &mut [S], width: u32, height: u32, size: u32) {
    let (columns, rows) = (width.div_ceil(size), height.div_ceil(size));
    // The same scatter every time, so a preview matches the result.
    let hash = |x: u32, y: u32, salt: u32| {
        let mut h = x.wrapping_mul(0x9e37_79b9) ^ y.wrapping_mul(0x85eb_ca6b) ^ salt;
        h ^= h >> 15;
        h = h.wrapping_mul(0x2c1b_3c6d);
        h ^= h >> 12;
        (h % 1000) as f32 / 1000.0
    };
    let point = |column: u32, row: u32| {
        (
            ((column as f32 + hash(column, row, 1)) * size as f32).min(width as f32 - 1.0),
            ((row as f32 + hash(column, row, 2)) * size as f32).min(height as f32 - 1.0),
        )
    };
    let source = pixels.to_vec();
    by_rows(pixels, width as usize * 4, |y, line| {
        let y = y as u32;
        for x in 0..width {
            let (column, row) = (x / size, y / size);
            let mut best = (f32::MAX, (x as f32, y as f32));
            for nr in row.saturating_sub(1)..(row + 2).min(rows) {
                for nc in column.saturating_sub(1)..(column + 2).min(columns) {
                    let (px, py) = point(nc, nr);
                    let d = (px - x as f32).powi(2) + (py - y as f32).powi(2);
                    if d < best.0 {
                        best = (d, (px, py));
                    }
                }
            }
            let (px, py) = (best.1.0 as u32, best.1.1 as u32);
            let from = ((py * width + px) * 4) as usize;
            let to = (x * 4) as usize;
            line[to..to + 4].copy_from_slice(&source[from..from + 4]);
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn blurs_distortions_and_generators_change_the_picture_as_meant() {
        let (w, h) = (40_u32, 40_u32);
        // A black dot in the middle of white.
        let dot = || {
            let mut pixels = vec![255_u8; (w * h * 4) as usize];
            for y in 18..22 {
                for x in 18..22 {
                    pixels[((y * w + x) * 4) as usize..][..3].copy_from_slice(&[0, 0, 0]);
                }
            }
            pixels
        };
        let gray = |pixels: &[u8], x: u32, y: u32| pixels[((y * w + x) * 4) as usize];
        let run = |filter: Filter| {
            let mut pixels = dot();
            filter.apply(&mut pixels, w, h, None, [0, 0]);
            pixels
        };
        // Motion blur smears the dot sideways, not up.
        let smeared = run(Filter::MotionBlur {
            angle: 0.0,
            distance: 12.0,
        });
        assert!(gray(&smeared, 24, 20) < 230 && gray(&smeared, 20, 26) > 250);
        assert!(
            gray(
                &run(Filter::RadialBlur {
                    angle: 30.0,
                    center: [0.5, 0.5]
                }),
                20,
                20
            ) < 255
        );
        assert!(
            gray(
                &run(Filter::ZoomBlur {
                    amount: 0.5,
                    center: [0.5, 0.5]
                }),
                20,
                20
            ) < 255
        );
        assert_ne!(run(Filter::Smooth), dot());
        // Distortions move the dot; Polar there and back is close.
        assert_ne!(
            run(Filter::Wave {
                amplitude: 3.0,
                wavelength: 10.0
            }),
            dot()
        );
        assert_ne!(
            run(Filter::Ripple {
                amplitude: 2.0,
                wavelength: 6.0
            }),
            dot()
        );
        assert!(
            gray(&run(Filter::Pinch { amount: -0.8 }), 23, 20) < 128,
            "swelled out"
        );
        assert!(
            gray(&run(Filter::Fisheye { amount: 1.0 }), 23, 20) < 128,
            "bulged"
        );
        assert_ne!(run(Filter::Polar { inverse: false }), dot());
        assert_ne!(run(Filter::Twirl { angle: 180.0 }), dot());
        assert_ne!(
            run(Filter::ZigZag {
                amplitude: 4.0,
                folds: 3.0
            }),
            dot()
        );
        assert_ne!(run(Filter::Crystallize { size: 6 }), dot());
        // Smart Smoothing: a jagged staircase line gets soft edge steps,
        // and a one pixel line stays as dark.
        let (sw, sh) = (40_u32, 40_u32);
        let mut stairs = vec![0_u8; (sw * sh * 4) as usize];
        for y in 0..sh {
            // Steps four pixels wide, two pixels thick.
            let x0 = (y / 4) * 4;
            for x in x0..(x0 + 6).min(sw) {
                let at = ((y * sw + x) * 4) as usize;
                stairs[at..at + 4].copy_from_slice(&[0, 0, 0, 255]);
            }
        }
        let before_ink: u32 = stairs
            .as_chunks::<4>()
            .0
            .iter()
            .map(|p| u32::from(p[3]))
            .sum();
        Filter::SmartSmooth {
            strength: 0.5,
            remove_noise: false,
        }
        .apply(&mut stairs, sw, sh, None, [0, 0]);
        // Where each row's line starts: four pixel jumps before, at most
        // two after (a smooth diagonal).
        let start =
            |pixels: &[u8], y: u32| (0..sw).find(|x| pixels[((y * sw + x) * 4 + 3) as usize] > 127);
        let jumps: Vec<u32> = (5..sh - 5)
            .filter_map(|y| Some(start(&stairs, y)?.abs_diff(start(&stairs, y - 1)?)))
            .collect();
        assert!(
            jumps.iter().all(|jump| *jump <= 2),
            "smooth steps: {jumps:?}"
        );
        let after_ink: u32 = stairs
            .as_chunks::<4>()
            .0
            .iter()
            .map(|p| u32::from(p[3]))
            .sum();
        let ratio = after_ink as f32 / before_ink as f32;
        assert!((0.75..1.25).contains(&ratio), "as much ink: {ratio}");
        let mut thin = vec![0_u8; (sw * sh * 4) as usize];
        for x in 0..sw {
            let at = ((20 * sw + x) * 4) as usize;
            thin[at..at + 4].copy_from_slice(&[0, 0, 0, 255]);
        }
        Filter::SmartSmooth {
            strength: 1.0,
            remove_noise: false,
        }
        .apply(&mut thin, sw, sh, None, [0, 0]);
        let darkest = thin
            .as_chunks::<4>()
            .0
            .iter()
            .map(|p| p[3])
            .max()
            .unwrap_or(0);
        assert!(darkest > 200, "a thin line survives: {darkest}");
        assert!(
            gray(&run(Filter::LensBlur { radius: 4 }), 20, 20) < 255,
            "the dot spreads"
        );
        // A faint speck smooths away; the dot's hard edge stays.
        let mut speck = dot();
        speck[0] = speck[0].saturating_sub(10);
        let before = speck[0];
        Filter::JpegNoise { strength: 1.0 }.apply(&mut speck, w, h, None, [0, 0]);
        assert!(speck[0] > before, "the speck fades into its neighbours");
        assert_eq!(gray(&speck, 20, 20), gray(&dot(), 20, 20), "edges stay");
        let aberrated = run(Filter::Aberration { shift: 3.0 });
        assert_ne!(aberrated, dot());
        let retro = run(Filter::Retro { amount: 1.0 });
        assert!(retro[0] != retro[2], "warm, not gray");
        // Generators fill the layer.
        let noise = run(Filter::PerlinNoise {
            scale: 8.0,
            amplitude: 1.0,
            attenuation: 0.5,
            repetition: 4,
            offset: [0.0, 0.0],
        });
        let values: std::collections::HashSet<u8> = noise.chunks(4).map(|p| p[0]).collect();
        assert!(values.len() > 20, "varied");
        let clouds = run(Filter::Clouds {
            from: [0, 0, 255],
            to: [255, 255, 255],
        });
        assert!(
            clouds.chunks(4).all(|p| p[2] == 255 && p[3] == 255),
            "between the two colors"
        );
        // Unsharp mask brightens the gray beside a darker dot.
        let mut sharp: Vec<u8> = dot()
            .iter()
            .map(|v| if *v == 255 { 160 } else { 80 })
            .collect();
        for p in sharp.chunks_mut(4) {
            p[3] = 255;
        }
        Filter::Unsharp {
            radius: 2.0,
            amount: 1.5,
            threshold: 0.0,
        }
        .apply(&mut sharp, w, h, None, [0, 0]);
        assert!(gray(&sharp, 23, 20) > 160 && gray(&sharp, 19, 20) < 80);
        // Line width: an ink line on clear grows and thins.
        let mut line = vec![0_u8; (w * h * 4) as usize];
        for x in 5..35 {
            line[((20 * w + x) * 4) as usize..][..4].copy_from_slice(&[0, 0, 0, 255]);
        }
        let mut thick = line.clone();
        Filter::LineWidth { by: 2.0 }.apply(&mut thick, w, h, None, [0, 0]);
        let cover = |pixels: &[u8], y: u32| pixels[((y * w + 20) * 4 + 3) as usize];
        assert_eq!(cover(&thick, 21), 255, "thicker");
        assert!(
            cover(&thick, 22) > 0 && cover(&thick, 24) == 0,
            "by two pixels"
        );
        let mut thin = thick.clone();
        Filter::LineWidth { by: -2.0 }.apply(&mut thin, w, h, None, [0, 0]);
        assert_eq!(thin[((22 * w + 20) * 4 + 3) as usize], 0, "thin again");
        // Remove Dust: a lone speck goes.
        let mut specks = vec![0_u8; (w * h * 4) as usize];
        specks[((5 * w + 5) * 4 + 3) as usize] = 255;
        Filter::Dust { size: 3 }.apply(&mut specks, w, h, None, [0, 0]);
        assert!(specks.chunks(4).all(|p| p[3] == 0));
    }

    #[test]
    fn line_extraction_finds_the_lines_of_a_picture() {
        // A gray photo-like ground with a dark stripe and a black blot.
        let (w, h) = (60_u32, 40_u32);
        let mut pixels: Vec<u8> = Vec::new();
        for y in 0..h {
            for x in 0..w {
                let value = if (28..31).contains(&x) {
                    40
                } else if x < 8 && y < 8 {
                    0
                } else {
                    200
                };
                pixels.extend_from_slice(&[value, value, value, 255]);
            }
        }
        Filter::LineExtraction {
            sensitivity: 0.6,
            black: 0.1,
            smooth: 1.0,
        }
        .apply(&mut pixels, w, h, None, [0, 0]);
        let alpha = |x: u32, y: u32| pixels[((y * w + x) * 4 + 3) as usize];
        assert!(alpha(29, 20) > 200, "the stripe is a line");
        assert!(alpha(45, 20) < 20, "the plain ground is clear");
        assert!(alpha(2, 2) > 200, "dark areas fill in");
        assert_eq!(&pixels[..3], &[0, 0, 0], "black line art");
    }
    use crate::select::Op;

    fn image() -> Vec<u8> {
        let mut pixels = Vec::new();
        for y in 0..8_u8 {
            for x in 0..8_u8 {
                pixels.extend([x * 30, y * 30, 128, 255]);
            }
        }
        pixels
    }

    #[test]
    fn corrections_read_back_from_their_text() {
        let curve = sue_model::Response::new(&[[0.0, 0.1], [0.5, 0.3], [1.0, 1.0]]);
        let mut shifts = [[0.0; 3]; 3];
        shifts[2][1] = -0.5;
        for filter in [
            Filter::BrightnessContrast {
                brightness: 0.2,
                contrast: -0.1,
            },
            Filter::HueSaturation {
                hue: 30.0,
                saturation: 0.5,
                luminosity: 0.0,
            },
            Filter::Levels {
                black: 0.1,
                white: 0.9,
                gamma: 1.5,
                out_black: 0.0,
                out_white: 1.0,
            },
            Filter::ToneCurve {
                rgb: curve,
                red: sue_model::Response::LINEAR,
                green: curve,
                blue: sue_model::Response::LINEAR,
                channel: 0,
            },
            Filter::ColorBalance { shifts, range: 1 },
            Filter::Invert,
            Filter::Posterize { levels: 4 },
            Filter::Binarize { threshold: 0.4 },
            Filter::GradientMap {
                from: [1, 2, 3],
                to: [250, 128, 0],
            },
        ] {
            let text = filter.to_text().unwrap();
            assert_eq!(Filter::from_text(&text), Some(filter), "{text}");
        }
        assert_eq!(
            Filter::GaussianBlur { radius: 2.0 }.to_text(),
            None,
            "not a correction"
        );
        assert_eq!(Filter::from_text("nonsense:1"), None);
    }

    #[test]
    fn tonal_corrections_follow_their_settings() {
        let run = |filter: Filter, pixel: [u8; 4]| {
            let mut pixels = pixel.to_vec();
            filter.apply(&mut pixels, 1, 1, None, [0, 0]);
            [pixels[0], pixels[1], pixels[2], pixels[3]]
        };
        let linear = sue_model::Response::LINEAR;
        // A tone curve that darkens red only.
        let dark = sue_model::Response::new(&[[0.0, 0.0], [1.0, 0.5]]);
        let curve = Filter::ToneCurve {
            rgb: linear,
            red: dark,
            green: linear,
            blue: linear,
            channel: 1,
        };
        assert_eq!(run(curve, [200, 100, 50, 255]), [100, 100, 50, 255]);
        // Levels: the input white at 50% makes the middle white.
        let levels = Filter::Levels {
            black: 0.0,
            white: 0.5,
            gamma: 1.0,
            out_black: 0.0,
            out_white: 1.0,
        };
        assert_eq!(run(levels, [128, 64, 0, 200]), [255, 128, 0, 200]);
        // Color balance toward red in the midtones warms a gray.
        let mut shifts = [[0.0; 3]; 3];
        shifts[1][0] = 1.0;
        let balanced = run(
            Filter::ColorBalance { shifts, range: 1 },
            [128, 128, 128, 255],
        );
        assert!(balanced[0] > 128 && balanced[1] == 128, "{balanced:?}");
        // A gradient map from navy to yellow.
        let map = Filter::GradientMap {
            from: [0, 0, 80],
            to: [255, 255, 0],
        };
        assert_eq!(run(map, [0, 0, 0, 255]), [0, 0, 80, 255]);
        assert_eq!(run(map, [255, 255, 255, 255]), [255, 255, 0, 255]);
    }

    #[test]
    fn point_filters_follow_their_definitions() {
        let mut pixels = vec![10_u8, 20, 30, 200];
        Filter::Invert.apply(&mut pixels, 1, 1, None, [0, 0]);
        assert_eq!(pixels, [245, 235, 225, 200]);
        let mut gray = vec![100_u8, 100, 100, 255];
        Filter::Binarize { threshold: 0.5 }.apply(&mut gray, 1, 1, None, [0, 0]);
        assert_eq!(gray, [0, 0, 0, 255]);
        let mut poster = vec![100_u8, 200, 0, 255];
        Filter::Posterize { levels: 2 }.apply(&mut poster, 1, 1, None, [0, 0]);
        assert_eq!(poster, [0, 255, 0, 255]);
        let mut red = vec![255_u8, 0, 0, 255];
        Filter::HueSaturation {
            hue: 120.0,
            saturation: 0.0,
            luminosity: 0.0,
        }
        .apply(&mut red, 1, 1, None, [0, 0]);
        assert_eq!(red, [0, 255, 0, 255]);
        let mut white = vec![255_u8, 255, 255, 255, 0, 0, 0, 255];
        Filter::BrightnessToOpacity { rgb: [9, 9, 9] }.apply(&mut white, 2, 1, None, [0, 0]);
        assert_eq!(white, [9, 9, 9, 0, 9, 9, 9, 255]);
        let mut same = vec![1_u8, 2, 3, 4];
        Filter::BrightnessContrast {
            brightness: 0.0,
            contrast: 0.0,
        }
        .apply(&mut same, 1, 1, None, [0, 0]);
        assert_eq!(same, [1, 2, 3, 4]);
    }

    #[test]
    fn blurs_keep_flat_areas_and_soften_edges() {
        let mut flat = [50_u8, 60, 70, 255].repeat(16 * 16);
        Filter::GaussianBlur { radius: 3.0 }.apply(&mut flat, 16, 16, None, [0, 0]);
        assert!(
            flat.as_chunks::<4>()
                .0
                .iter()
                .all(|p| *p == [50, 60, 70, 255])
        );
        let mut edge: Vec<u8> = Vec::new();
        for x in 0..16 {
            edge.extend(if x < 8 {
                [0, 0, 0, 255]
            } else {
                [255, 255, 255, 255]
            });
        }
        Filter::GaussianBlur { radius: 2.0 }.apply(&mut edge, 16, 1, None, [0, 0]);
        assert!(edge[7 * 4] > 0 && edge[8 * 4] < 255);
        // A clear neighbor does not darken a white pixel.
        let mut halo = vec![255_u8, 255, 255, 255, 0, 0, 0, 0];
        Filter::GaussianBlur { radius: 1.0 }.apply(&mut halo, 2, 1, None, [0, 0]);
        assert_eq!(&halo[..3], &[255, 255, 255]);
        let mut blocks = image();
        Filter::Mosaic { size: 4 }.apply(&mut blocks, 8, 8, None, [0, 0]);
        assert_eq!(&blocks[..4], &blocks[3 * 4..4 * 4]);
    }

    #[test]
    fn selections_keep_the_rest_untouched() {
        let mut pixels = image();
        let before = pixels.clone();
        let mut selection = Selection::new(8, 8);
        selection.rect([0, 0, 4, 8], Op::Replace);
        Filter::Invert.apply(&mut pixels, 8, 8, Some(&selection), [0, 0]);
        assert_ne!(&pixels[..4], &before[..4]);
        assert_eq!(&pixels[6 * 4..7 * 4], &before[6 * 4..7 * 4]);
    }

    #[test]
    fn glow_shadow_and_inflate_work_round_what_is_drawn() {
        let (w, h) = (60_u32, 60_u32);
        // A gray square on clear.
        let square = || {
            let mut pixels = vec![0_u8; (w * h * 4) as usize];
            for y in 20..40 {
                for x in 20..40 {
                    pixels[((y * w + x) * 4) as usize..][..4]
                        .copy_from_slice(&[128, 128, 128, 255]);
                }
            }
            pixels
        };
        let at = |pixels: &[u8], x: u32, y: u32| {
            let index = ((y * w + x) * 4) as usize;
            [
                pixels[index],
                pixels[index + 1],
                pixels[index + 2],
                pixels[index + 3],
            ]
        };
        let run = |filter: Filter| {
            let mut pixels = square();
            filter.apply(&mut pixels, w, h, None, [0, 0]);
            pixels
        };
        // Glow: red light just outside, nothing far away.
        let glowing = run(Filter::Glow {
            radius: 6.0,
            strength: 1.0,
            rgb: [255, 0, 0],
        });
        let near = at(&glowing, 17, 30);
        assert!(near[3] > 20 && near[0] == 255 && near[1] == 0, "{near:?}");
        assert_eq!(at(&glowing, 2, 2)[3], 0);
        // Drop shadow: dark below and right, clear above and left.
        let shadowed = run(Filter::DropShadow {
            dx: 8.0,
            dy: 8.0,
            blur: 0.0,
            opacity: 1.0,
            rgb: [0, 0, 0],
        });
        assert_eq!(at(&shadowed, 44, 44), [0, 0, 0, 255]);
        assert_eq!(at(&shadowed, 18, 18)[3], 0);
        assert_eq!(at(&shadowed, 30, 30), [128, 128, 128, 255], "drawn over it");
        // Inflate: lit at the top left edge, shaded at the bottom right.
        let puffed = run(Filter::Inflate {
            size: 6.0,
            depth: 1.0,
        });
        assert!(at(&puffed, 21, 21)[0] > 140, "{:?}", at(&puffed, 21, 21));
        assert!(at(&puffed, 38, 38)[0] < 116, "{:?}", at(&puffed, 38, 38));
        assert_eq!(at(&puffed, 2, 2)[3], 0);
    }

    #[test]
    fn level_correction_has_its_channels() {
        let old = Filter::from_text("levels:0.1,0.9,1.2,0,1").unwrap();
        let upgraded = old.upgraded();
        let Filter::ChannelLevels { sets, .. } = upgraded else {
            panic!("{upgraded:?}");
        };
        assert_eq!(sets[0], [0.1, 0.9, 1.2, 0.0, 1.0]);
        // Only RGB changed: written with every channel, read back.
        let text = upgraded.to_text().unwrap();
        assert!(text.contains('|'), "{text}");
        assert_eq!(Filter::from_text(&text), Some(upgraded));
        // Red alone pulled down: the grown text, read back.
        let mut red = [super::LEVELS_SAME; 4];
        red[1] = [0.0, 1.0, 1.0, 0.0, 0.5];
        let filter = Filter::ChannelLevels {
            sets: red,
            channel: 1,
        };
        let text = filter.to_text().unwrap();
        assert!(text.contains('|'), "{text}");
        assert_eq!(
            Filter::from_text(&text),
            Some(Filter::ChannelLevels {
                sets: red,
                channel: 0
            })
        );
        let mut pixel = vec![200_u8, 200, 200, 255];
        filter.apply(&mut pixel, 1, 1, None, [0, 0]);
        assert_eq!(&pixel[..3], &[100, 200, 200], "only red changes");
        assert!(filter.per_channel());
        assert_eq!(Filter::from_text("levels:1,2|3"), None);
    }

    #[test]
    fn gradient_map_stops_map_brightness_and_mix_by_opacity() {
        use crate::gradient_map::{GradientMap, Stop};
        let old = Filter::from_text("gradient:102030,f0e0d0")
            .unwrap()
            .upgraded();
        // Written with its stops, read back the same.
        let text = old.to_text().unwrap();
        assert_eq!(Filter::from_text(&text), Some(old), "{text}");
        let mut map = GradientMap::of(&[
            Stop::new(0.0, [0, 0, 255]),
            Stop::new(0.5, [255, 0, 0]),
            Stop::new(1.0, [255, 255, 0]),
        ])
        .unwrap();
        let filter = Filter::Gradient { map };
        let text = filter.to_text().unwrap();
        assert_eq!(Filter::from_text(&text), Some(filter), "{text}");
        let gray = |value: u8| {
            let mut pixel = vec![value, value, value, 255];
            filter.apply(&mut pixel, 1, 1, None, [0, 0]);
            [pixel[0], pixel[1], pixel[2]]
        };
        assert_eq!(gray(0), [0, 0, 255]);
        assert_eq!(gray(255), [255, 255, 0]);
        assert_eq!(gray(128)[0], 255, "the middle stop");
        // A half opaque stop mixes its color over the original.
        map.stop_mut(0).unwrap().alpha = 128;
        let half = Filter::Gradient { map };
        let mut pixel = vec![0_u8, 0, 0, 255];
        half.apply(&mut pixel, 1, 1, None, [0, 0]);
        assert_eq!(&pixel[..3], &[0, 0, 128]);
    }

    #[test]
    fn radial_and_zoom_blur_turn_round_their_centre() {
        let (w, h) = (40_u32, 40_u32);
        let mut dot = vec![0_u8; (w * h * 4) as usize];
        for y in 4..8 {
            for x in 18..22 {
                let at = ((y * w + x) * 4) as usize;
                dot[at..at + 4].copy_from_slice(&[0, 0, 0, 255]);
            }
        }
        let run = |filter: Filter| {
            let mut pixels = dot.clone();
            filter.apply(&mut pixels, w, h, None, [0, 0]);
            pixels
        };
        // A dot at the centre stays a dot; far from it, it smears.
        let at_dot = run(Filter::RadialBlur {
            angle: 60.0,
            center: [0.5, 6.0 / 40.0],
        });
        let off = run(Filter::RadialBlur {
            angle: 60.0,
            center: [0.5, 0.5],
        });
        let alpha = |pixels: &[u8], x: u32, y: u32| pixels[((y * w + x) * 4 + 3) as usize];
        assert!(alpha(&at_dot, 20, 6) > 200, "{}", alpha(&at_dot, 20, 6));
        assert!(alpha(&off, 20, 6) < alpha(&at_dot, 20, 6));
        let zoomed = run(Filter::ZoomBlur {
            amount: 0.6,
            center: [0.5, 6.0 / 40.0],
        });
        assert!(alpha(&zoomed, 20, 6) > 200);
    }

    /// The blurs along a path add their samples up unrounded: never more
    /// than a level from adding up rounded ones, over edges, faint and
    /// empty places alike.
    #[test]
    fn a_blur_along_a_path_is_what_its_samples_give() {
        let (w, h) = (300_u32, 90_u32);
        let picture: Vec<u8> = (0..w * h)
            .flat_map(|i| {
                let (x, y) = (i % w, i / w);
                let alpha = match (x / 40 + y / 30) % 4 {
                    0 => 0,
                    1 => 255,
                    2 => (x * 7 + y * 3) as u8,
                    _ => 128,
                };
                [(x * 5) as u8, (y * 9) as u8, (x * y) as u8, alpha]
            })
            .collect();
        let steps = along_steps(24, |t| 1.0 - 0.3 * (t + 1.0) / 2.0);
        let at = |x: f32, y: f32, step: usize| {
            let scale = steps[step];
            (120.0 + (x - 120.0) * scale, 30.0 + (y - 30.0) * scale)
        };
        let mut blurred = picture.clone();
        along(&mut blurred, w, h, steps.len(), at);
        let sampler = Sampler {
            source: &picture,
            width: w,
            height: h,
        };
        let mut most = [0; 4];
        for (i, pixel) in blurred.as_chunks::<4>().0.iter().enumerate() {
            let (x, y) = (i as u32 % w, i as u32 / w);
            let mut sum = [0.0_f32; 4];
            for step in 0..steps.len() {
                let (sx, sy) = at(x as f32 + 0.5, y as f32 + 0.5, step);
                let sample = sampler.at(sx, sy);
                let alpha = sample[3].fraction();
                for channel in 0..3 {
                    sum[channel] += sample[channel].level() * alpha;
                }
                sum[3] += alpha;
            }
            let alpha = sum[3] / steps.len() as f32 * 255.0;
            most[3] = most[3].max((alpha - f32::from(pixel[3])).abs().ceil() as i32);
            if alpha > 24.0 {
                for channel in 0..3 {
                    let value = sum[channel] / sum[3];
                    let off = (value - f32::from(pixel[channel])).abs().ceil() as i32;
                    most[channel] = most[channel].max(off);
                }
            }
        }
        assert!(most.iter().all(|&off| off <= 2), "{most:?}");
    }

    /// How long the blurs along a path take on a large layer, on one core.
    #[test]
    #[ignore = "a measurement"]
    fn blurs_along_a_path_cost() {
        let (w, h) = (4_000_u32, 4_000_u32);
        let picture: Vec<u8> = (0..w * h * 4).map(|i| (i * 7 % 251) as u8 | 128).collect();
        for filter in [
            Filter::ZoomBlur {
                amount: 0.3,
                center: [0.5, 0.5],
            },
            Filter::RadialBlur {
                angle: 10.0,
                center: [0.5, 0.5],
            },
            Filter::MotionBlur {
                angle: 30.0,
                distance: 20.0,
            },
        ] {
            let mut pixels = picture.clone();
            let start = sue_core::clock::Instant::now();
            filter.apply(&mut pixels, w, h, None, [0, 0]);
            println!("{filter:?}: {:?}", start.elapsed());
        }
    }

    #[test]
    fn perlin_noise_follows_its_settings() {
        let (w, h) = (32_u32, 32_u32);
        let run = |filter: Filter| {
            let mut pixels = vec![0_u8; (w * h * 4) as usize];
            filter.apply(&mut pixels, w, h, None, [0, 0]);
            pixels
        };
        let noise = |offset: [f32; 2], repetition: u32, amplitude: f32| Filter::PerlinNoise {
            scale: 10.0,
            amplitude,
            attenuation: 0.5,
            repetition,
            offset,
        };
        let base = run(noise([0.0, 0.0], 4, 1.0));
        // An offset of 5 across shows the same pattern 5 pixels on.
        let moved = run(noise([5.0, 0.0], 4, 1.0));
        for y in 0..h {
            for x in 0..w - 5 {
                let at = |x: u32| ((y * w + x) * 4) as usize;
                assert_eq!(moved[at(x)], base[at(x + 5)], "{x},{y}");
            }
        }
        // More layers, a rougher pattern; no amplitude, flat gray.
        assert_ne!(run(noise([0.0, 0.0], 1, 1.0)), base);
        assert!(
            run(noise([0.0, 0.0], 4, 0.0))
                .as_chunks::<4>()
                .0
                .iter()
                .all(|pixel| pixel[0] == 128)
        );
    }

    #[test]
    fn curved_surface_bulges_the_middle() {
        let (w, h) = (41_u32, 41_u32);
        let mut grid = vec![255_u8; (w * h * 4) as usize];
        // A dark column a little right of the middle.
        for y in 0..h {
            let at = ((y * w + 24) * 4) as usize;
            grid[at..at + 3].fill(0);
        }
        let column = |pixels: &[u8]| {
            (0..w)
                .min_by_key(|x| pixels[((20 * w + x) * 4) as usize])
                .unwrap()
        };
        for axis in [0, 1] {
            let mut pixels = grid.clone();
            Filter::CurvedSurface { amount: 1.0, axis }.apply(&mut pixels, w, h, None, [0, 0]);
            assert!(column(&pixels) > 24, "bulged out: {}", column(&pixels));
            let mut pixels = grid.clone();
            Filter::CurvedSurface { amount: -1.0, axis }.apply(&mut pixels, w, h, None, [0, 0]);
            assert!(column(&pixels) < 24, "pressed in: {}", column(&pixels));
        }
        // Up and down only: a column stays where it is.
        let mut pixels = grid.clone();
        Filter::CurvedSurface {
            amount: 1.0,
            axis: 2,
        }
        .apply(&mut pixels, w, h, None, [0, 0]);
        assert_eq!(column(&pixels), 24);
    }

    #[test]
    fn artistic_flattens_colors_and_draws_lines() {
        let (w, h) = (48_u32, 48_u32);
        let mut picture = Vec::new();
        for y in 0..h {
            for x in 0..w {
                // A smooth ramp with a dark square on it.
                let inside = (16..32).contains(&x) && (16..32).contains(&y);
                let value = if inside { 30 } else { (x * 5) as u8 };
                picture.extend([value, value / 2 + 60, 200, 255]);
            }
        }
        let artistic = |process: u8, colors: u32| Filter::Artistic {
            process,
            line_width: 2.0,
            simplicity: 0.2,
            density: 0.8,
            line_opacity: 1.0,
            antialias: false,
            blending: 0.0,
            color_blur: 0.0,
            colors,
        };
        let run = |filter: Filter| {
            let mut pixels = picture.clone();
            filter.apply(&mut pixels, w, h, None, [0, 0]);
            pixels
        };
        let tones = |pixels: &[u8]| {
            let mut seen: Vec<u8> = pixels.as_chunks::<4>().0.iter().map(|p| p[0]).collect();
            seen.sort_unstable();
            seen.dedup();
            seen.len()
        };
        // Colors only: few tones, no line.
        let flat = run(artistic(2, 3));
        assert!(tones(&flat) <= 3, "{}", tones(&flat));
        // Lines only: black on clear, round the square.
        let lines = run(artistic(1, 3));
        let edge = (12..21)
            .map(|x| ((24 * w + x) * 4) as usize)
            .max_by_key(|at| lines[at + 3])
            .unwrap();
        assert_eq!(
            &lines[edge..edge + 4],
            &[0, 0, 0, 255],
            "a line at the edge"
        );
        let far = ((4 * w + 4) * 4 + 3) as usize;
        assert_eq!(lines[far], 0, "clear away from it");
        // Both: lines drawn over the flat colors.
        let both = run(artistic(0, 3));
        assert_eq!(&both[edge..edge + 3], &[0, 0, 0]);
        assert_eq!(both[far], 255);
    }

    #[test]
    fn smart_smoothing_can_remove_noise_first() {
        let (w, h) = (20_u32, 20_u32);
        let mut specks = vec![0_u8; (w * h * 4) as usize];
        let at = ((10 * w + 10) * 4) as usize;
        specks[at..at + 4].copy_from_slice(&[0, 0, 0, 255]);
        let mut kept = specks.clone();
        Filter::SmartSmooth {
            strength: super::SMART_LEVELS[0],
            remove_noise: true,
        }
        .apply(&mut specks, w, h, None, [0, 0]);
        assert!(specks.as_chunks::<4>().0.iter().all(|pixel| pixel[3] == 0));
        Filter::SmartSmooth {
            strength: super::SMART_LEVELS[0],
            remove_noise: false,
        }
        .apply(&mut kept, w, h, None, [0, 0]);
        assert!(kept.as_chunks::<4>().0.iter().any(|pixel| pixel[3] > 0));
        let _english = sue_lang::scope(sue_lang::ENGLISH);
        assert_eq!(Filter::Smooth.label(), "Smoothing");
    }
}

#[cfg(test)]
#[path = "filters_exact_tests.rs"]
mod exact_tests;
