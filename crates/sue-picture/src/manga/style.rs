//! Each panel can have its own line. The lines are kept on the frame
//! layer, in the order of its panels.

use sue_core::{Color, ColorSpace, Entity, Value};

use super::BORDER;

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

#[cfg(test)]
mod tests;
