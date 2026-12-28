//! Persist the artist's instructions separately from the masked fills.
//! The drawing IDs live in Value::Entity fields so project copies can
//! remap them. Renaming, reordering, wrapping and retiming keep the links.

use crate::doc::swatches;
use std::collections::HashSet;
use sue_core::{Arena, ColorSpace, EntityId, Value};

pub(super) const PROPERTY: &str = "anim.color_pins";
const VERSION: i64 = 1;
/// Limits the region history and the editor's per-drawing controls.
pub const MAX_PINS: usize = 64;
/// An explicit anchor on a particular drawing, in source raster pixels.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Mark {
    /// Stable across holds and wrapping a raster in a folder.
    pub ink: EntityId,
    /// Coordinates from the top left, prior to the camera transform.
    pub at: [f32; 2],
}

/// One region and its corrections. Dropping another mark for the same
/// pin on a later cel does not change the original.
#[derive(Clone, Debug, PartialEq)]
pub struct Pin {
    /// Stable and never recycled, even when the user removes this pin.
    pub id: u32,
    /// Literal color or offline fallback for a deleted swatch.
    pub color: [u8; 4],
    /// Optional Project Colors link.
    pub swatch: Option<EntityId>,
    /// Reserves an area without painting it.
    pub exclude: bool,
    /// One mark per drawing.
    pub marks: Vec<Mark>,
}

impl Pin {
    /// Replace or add a correction, never accumulating duplicates.
    pub fn place(&mut self, mark: Mark) {
        if let Some(old) = self.marks.iter_mut().find(|p| p.ink == mark.ink) {
            *old = mark
        } else {
            self.marks.push(mark)
        }
    }

    /// Color in an animation drawing, including held or interpolated
    /// keys in the linked Project Colors swatch.
    #[must_use]
    pub fn rgba_at(&self, arena: &Arena, time: sue_core::Time) -> [u8; 4] {
        self.swatch
            .and_then(|id| swatches::animation::sample(arena, id, time))
            .map(display_rgba)
            .unwrap_or(self.color)
    }

    /// Preview in display colors, matching linked fills.
    #[must_use]
    pub fn rgba(&self, arena: &Arena) -> [u8; 4] {
        self.swatch
            .and_then(|id| project_rgba(arena, id))
            .unwrap_or(self.color)
    }
}

/// Resolve the same displayed color as the linked layer.
#[must_use]
pub fn project_rgba(arena: &Arena, id: EntityId) -> Option<[u8; 4]> {
    swatches::color(arena, id).map(display_rgba)
}

fn display_rgba(color: sue_core::Color) -> [u8; 4] {
    let color = color.to_space(ColorSpace::Srgb);
    let [r, g, b] = color.rgb;
    [r, g, b, color.alpha].map(|v| (v.clamp(0., 1.) * 255.).round() as u8)
}

/// Per-animation-folder state. Timeline direction and review range are
/// per invocation and cannot invalidate saved marks.
#[derive(Clone, Debug, PartialEq)]
pub struct Pins {
    next: u32,
    /// Maximum gap in pixels. Zero respects every opening.
    pub gap: u32,
    /// Active regions and exclusions, in creation order.
    pub pins: Vec<Pin>,
}

impl Default for Pins {
    fn default() -> Self {
        Self {
            next: 1,
            gap: 0,
            pins: Vec::new(),
        }
    }
}

impl Pins {
    /// A new color or exclusion. Returns its stable identifier.
    pub fn add(
        &mut self,
        mark: Mark,
        color: [u8; 4],
        swatch: Option<EntityId>,
        exclude: bool,
    ) -> Option<u32> {
        if self.pins.len() >= MAX_PINS {
            return None;
        }
        let id = self.next;
        self.next = self.next.checked_add(1)?;
        self.pins.push(Pin {
            id,
            color,
            swatch,
            exclude,
            marks: vec![mark],
        });
        Some(id)
    }

    /// Access a single tracked region.
    #[must_use]
    pub fn get(&self, id: u32) -> Option<&Pin> {
        self.pins.iter().find(|p| p.id == id)
    }

    /// Load the artist's marks. Reject unknown versions rather than
    /// replacing the marks when opening a project from a newer Sue.
    #[must_use]
    pub fn read(arena: &Arena, folder: EntityId) -> Option<Self> {
        let Some(value) = arena.get_by_id(folder).ok()?.property(PROPERTY) else {
            return Some(Self::default());
        };
        Self::decode(value)
    }

    fn decode(value: &Value) -> Option<Self> {
        let Value::List(items) = value else {
            return None;
        };
        let [Value::Int(VERSION), next, gap, Value::List(pins)] = items.as_slice() else {
            return None;
        };
        if pins.len() > MAX_PINS {
            return None;
        }
        let next = u32::try_from(next.as_i64()?).ok()?;
        let gap = u32::try_from(gap.as_i64()?).ok()?;
        let mut out = Self {
            next,
            gap,
            pins: Vec::new(),
        };
        for value in pins {
            let Value::List(parts) = value else {
                return None;
            };
            let [
                id,
                Value::Bytes(bytes),
                swatch,
                Value::Bool(exclude),
                Value::List(raw),
            ] = parts.as_slice()
            else {
                return None;
            };
            let swatch = match swatch {
                Value::Entity(id) => Some(*id),
                Value::Bool(false) => None,
                _ => return None,
            };
            if raw.len() > 4096 {
                return None;
            }
            let mut marks = Vec::with_capacity(raw.len());
            for point in raw {
                let Value::List(pair) = point else {
                    return None;
                };
                let [Value::Entity(ink), Value::Vec2(at)] = pair.as_slice() else {
                    return None;
                };
                marks.push(Mark {
                    ink: *ink,
                    at: at.map(|n| n as f32),
                });
            }
            out.pins.push(Pin {
                id: u32::try_from(id.as_i64()?).ok()?,
                color: bytes.as_slice().try_into().ok()?,
                swatch,
                exclude: *exclude,
                marks,
            });
        }
        out.valid().then_some(out)
    }

    pub(super) fn valid(&self) -> bool {
        let mut ids = HashSet::new();
        self.next != 0
            && self.gap <= 3
            && self.pins.len() <= MAX_PINS
            && self.pins.iter().all(|pin| {
                let mut inks = HashSet::new();
                pin.id > 0
                    && pin.id < self.next
                    && ids.insert(pin.id)
                    && !pin.marks.is_empty()
                    && pin.marks.len() <= 4096
                    && pin.marks.iter().all(|mark| {
                        mark.ink != EntityId::NIL
                            && inks.insert(mark.ink)
                            && mark.at.iter().all(|v| v.is_finite() && *v >= 0.)
                    })
            })
    }

    pub(super) fn encode(&self) -> Value {
        let pins = self
            .pins
            .iter()
            .map(|p| {
                let marks = p
                    .marks
                    .iter()
                    .map(|m| {
                        Value::List(vec![Value::Entity(m.ink), Value::Vec2(m.at.map(f64::from))])
                    })
                    .collect();
                Value::List(vec![
                    Value::Int(i64::from(p.id)),
                    Value::Bytes(p.color.to_vec()),
                    p.swatch.map_or(Value::Bool(false), Value::Entity),
                    Value::Bool(p.exclude),
                    Value::List(marks),
                ])
            })
            .collect();
        Value::List(vec![
            Value::Int(VERSION),
            Value::Int(i64::from(self.next)),
            Value::Int(i64::from(self.gap)),
            Value::List(pins),
        ])
    }
}
