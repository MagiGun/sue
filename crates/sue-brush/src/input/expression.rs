//! Optional input settings shared by live drawing, saved brushes and
//! replay. These are fixed for a stroke, so they use tagged fields
//! instead of adding parameters to every point.

use sue_model::BrushPreset;

const CORRECT: &str = "input.correct_velocity";
const SPEED: &str = "input.full_speed";
const HOLD: &str = "input.hold_lift";
const PREVIEW: &str = "input.stroke_preview";
const SIZE: &str = "input.taper_size_min";
const OPACITY: &str = "input.taper_opacity_min";
const DENSITY: &str = "input.taper_density_min";

/// How the pen's motion drives this brush. Taper minima are fractions
/// of the value *after* pressure, tilt, speed and other dynamics.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct StrokeResponse {
    /// Estimate velocity along the path even through tight turns.
    pub correct_velocity: bool,
    /// Layer pixels per second at the right edge of the velocity graph.
    pub full_speed: f32,
    /// Show the stabilizer's remaining path while the pen is down.
    pub stroke_preview: bool,
    /// End at the last contact pressure instead of ramping to zero on lift.
    pub hold_lift: bool,
    /// Size left at either tip when size taper is on.
    pub size_min: f32,
    /// Opacity left at either tip when opacity taper is on.
    pub opacity_min: f32,
    /// When present, taper brush density too, down to this fraction.
    pub density_min: Option<f32>,
}

impl Default for StrokeResponse {
    fn default() -> Self {
        Self {
            correct_velocity: false,
            full_speed: 2000.0,
            stroke_preview: false,
            hold_lift: false,
            size_min: 0.0,
            opacity_min: 0.0,
            density_min: None,
        }
    }
}

impl StrokeResponse {
    /// Read this brush's response, with neutral defaults for missing fields.
    #[must_use]
    pub fn from_preset(preset: &BrushPreset) -> Self {
        let on = |key| preset.extra(key) == Some(&[1][..]);
        let number = |key| {
            std::str::from_utf8(preset.extra(key)?)
                .ok()?
                .parse::<f32>()
                .ok()
                .filter(|v| v.is_finite())
        };
        let minimum = |key| number(key).map(|v| v.clamp(0.0, 1.0));
        Self {
            correct_velocity: on(CORRECT),
            full_speed: number(SPEED)
                .unwrap_or(Self::default().full_speed)
                .clamp(100.0, 10000.0),
            stroke_preview: on(PREVIEW),
            hold_lift: on(HOLD),
            size_min: minimum(SIZE).unwrap_or(0.0),
            opacity_min: minimum(OPACITY).unwrap_or(0.0),
            density_min: minimum(DENSITY),
        }
    }

    /// Omit neutral settings so unchanged brushes keep their hashes.
    pub fn write_to(self, preset: &mut BrushPreset) {
        preset.extra.retain(|(key, _)| {
            !matches!(
                key.as_str(),
                CORRECT | SPEED | PREVIEW | HOLD | SIZE | OPACITY | DENSITY
            )
        });
        let mut put = |key: &str, bytes| preset.extra.push((key.to_owned(), bytes));
        if self.correct_velocity {
            put(CORRECT, vec![1]);
        }
        if self.stroke_preview {
            put(PREVIEW, vec![1]);
        }
        if self.hold_lift {
            put(HOLD, vec![1]);
        }
        if self.full_speed != Self::default().full_speed {
            put(SPEED, self.full_speed.to_string().into_bytes());
        }
        for (key, value) in [
            (SIZE, (self.size_min > 0.0).then_some(self.size_min)),
            (
                OPACITY,
                (self.opacity_min > 0.0).then_some(self.opacity_min),
            ),
            (DENSITY, self.density_min),
        ] {
            if let Some(value) = value {
                put(key, value.to_string().into_bytes());
            }
        }
    }
}
