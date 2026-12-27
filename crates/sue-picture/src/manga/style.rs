//! Each panel can override the frame layer's line. The properties and
//! rendered pixels stay on the existing frame layer, in panel order.

use sue_core::{Color, ColorSpace, Entity, Value};

use super::{BORDER, Panel, frame_samples};

/// Default anti-aliasing width on a frame layer, in pixels.
pub const EDGE: &str = "frame.edge";
/// Per-panel lines, each a list of width, color and anti-aliasing width.
pub const STYLES: &str = "frame.styles";

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Style {
    pub width: f32,
    pub color: [u8; 3],
    pub edge: f32,
}

impl Style {
    /// Original frame folders specify a line width and an optional soft
    /// edge. Original layout layers use a one-pixel transition.
    #[must_use]
    pub fn base(layer: &Entity) -> Self {
        let number = |key, default| {
            layer
                .property(key)
                .and_then(Value::as_f64)
                .map(|value| value as f32)
                .filter(|value| value.is_finite() && *value >= 0.0)
                .unwrap_or(default)
        };
        Self {
            width: number(BORDER, 6.0),
            color: [0; 3],
            edge: number(EDGE, 1.0),
        }
    }

    fn decode(value: &Value) -> Option<Self> {
        let Value::List(fields) = value else {
            return None;
        };
        let [Value::Float(width), Value::Color(color), Value::Float(edge)] = fields.as_slice()
        else {
            return None;
        };
        let (width, edge) = (*width as f32, *edge as f32);
        if !width.is_finite() || !edge.is_finite() || width < 0.0 || edge < 0.0 {
            return None;
        }
        let color = color
            .to_space(ColorSpace::Srgb)
            .rgb
            .map(|v| (v.clamp(0.0, 1.0) * 255.0).round() as u8);
        Some(Self { width, color, edge })
    }
}

/// Missing entries, including panels newly added to the layer, use
/// the layer defaults. An unreadable entry never shifts its neighbors.
#[must_use]
pub fn read(layer: &Entity, count: usize) -> Vec<Style> {
    let base = Style::base(layer);
    let mut styles = vec![base; count];
    if let Some(Value::List(saved)) = layer.property(STYLES) {
        for (style, value) in styles.iter_mut().zip(saved) {
            *style = Style::decode(value).unwrap_or(base);
        }
    }
    styles
}

#[must_use]
pub fn encode(styles: &[Style]) -> Value {
    Value::List(
        styles
            .iter()
            .map(|style| {
                let [r, g, b] = style.color;
                Value::List(vec![
                    Value::Float(f64::from(style.width)),
                    Value::Color(Color::srgb8(r, g, b)),
                    Value::Float(f64::from(style.edge)),
                ])
            })
            .collect(),
    )
}

fn coverage(inside: f32, edge: f32) -> f32 {
    if edge == 0.0 {
        if inside >= 0.0 { 1.0 } else { 0.0 }
    } else {
        (inside / edge + 0.5).clamp(0.0, 1.0)
    }
}

/// The deepest panel owns each pixel, as for single-width frames.
/// Paint its color in the same pass that finds its signed distance.
/// A folder uses a separate mask while a layout paints the paper gutters.
#[must_use]
pub fn render(
    panels: &[Panel],
    size: [u32; 2],
    styles: &[Style],
    paper: Option<[u8; 3]>,
) -> (Vec<u8>, Option<Vec<u8>>) {
    assert_eq!(panels.len(), styles.len());
    let count = (size[0] * size[1]) as usize;
    let mut mask = paper.is_none().then(|| vec![0; count]);
    let background = paper.map_or([0; 4], |[r, g, b]| [r, g, b, 255]);
    let mut pixels = background.repeat(count);
    let widest = styles.iter().map(|s| s.width).fold(0.0, f32::max);
    let _ = frame_samples(panels, size, widest, |index, panel, d| {
        let Style { width, edge, color } = styles[panel];
        let pixel = &mut pixels[4 * index..4 * index + 4];
        if let Some(mask) = &mut mask {
            // The mask already smooths the outer side of the ink.
            mask[index] = (coverage(-d, edge) * 255.0).round() as u8;
            let alpha = if mask[index] > 0 && width > 0.0 {
                (coverage(d + width, edge) * 255.0).round() as u8
            } else {
                0
            };
            pixel[..3].copy_from_slice(if alpha > 0 { &color } else { &[0; 3] });
            pixel[3] = alpha;
        } else {
            let half = width / 2.0;
            let ink = if width > 0.0 {
                coverage(half - (d + half).abs(), edge)
            } else {
                0.0
            };
            let gutter = coverage(d, edge) * (1.0 - ink);
            let alpha = ink + gutter;
            if alpha == 0.0 {
                pixel.fill(0);
                return;
            }
            for channel in 0..3 {
                let line = f32::from(color[channel]) * (ink / alpha);
                let page = f32::from(background[channel]) * (gutter / alpha);
                pixel[channel] = (line + page).round() as u8;
            }
            pixel[3] = (alpha * 255.0).round() as u8;
        }
    });
    (pixels, mask)
}

#[cfg(test)]
mod tests;
