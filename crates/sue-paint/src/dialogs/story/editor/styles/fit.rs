//! All rectangles here use the text layer's own coordinates. A fit must
//! clear both the layer's raster and its offset frame on the page.

use egui::{Pos2, Rect, Vec2, pos2, vec2};
use sue_core::{Arena, EntityId, Value};
use sue_model::picture::LayerStyle;
use sue_type::raster::{TextMeasure, measure_runs};

use super::{Entry, Lettering};
use crate::{doc, manga};

pub(super) fn rect([x0, y0, x1, y1]: [f32; 4]) -> Rect {
    Rect::from_min_max(pos2(x0, y0), pos2(x1, y1))
}

fn usable(frame: Rect) -> bool {
    frame.is_finite() && frame.is_positive()
}

fn visible(entry: &Entry) -> Rect {
    let [w, h] = entry.size;
    let [x, y] = entry.offset.map(|v| v as f32);
    let raster = Rect::from_min_size(Pos2::ZERO, vec2(w as f32, h as f32));
    raster.intersect(raster.translate(vec2(-x, -y)))
}

/// An inscribed rectangle, kept inside the smallest part of the border.
/// A drawn outline can be concave, and a tail has no space for words.
fn interior(shape: &manga::Shape, line: f32) -> Option<Rect> {
    let frame = rect(shape.balloon()?);
    if !usable(frame) || !line.is_finite() {
        return None;
    }
    let size = match shape {
        manga::Shape::Ellipse(_) => frame.size() * std::f32::consts::FRAC_1_SQRT_2,
        manga::Shape::Rounded(_) => frame.size() * 0.85,
        manga::Shape::Flash(_) => frame.size() * 0.43,
        manga::Shape::Cloud(_) => {
            let puff = (frame.width().min(frame.height()) * 0.16).max(3.);
            frame.shrink(puff).size() * std::f32::consts::FRAC_1_SQRT_2
        }
        manga::Shape::Drawn(_) | manga::Shape::Tail(_) => return None,
    };
    let inner = Rect::from_center_size(frame.center(), size).shrink(line.max(0.) + 1.);
    usable(inner).then_some(inner)
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Balloon {
    layer: EntityId,
    revision: u64,
    pub frame: Rect,
}

/// Match only a visible body at this anchor. Never reach across a page
/// for a nearby balloon or fit into the bounding box of a freehand shape.
pub(super) fn balloon(arena: &Arena, entry: &Entry) -> Option<Balloon> {
    let anchor = Pos2::from(entry.draft.at);
    let [dx, dy] = entry.offset.map(|n| n as f32);
    for info in doc::layers(arena, entry.page).into_iter().rev() {
        let Ok(layer) = arena.get_by_id(info.id) else {
            continue;
        };
        if layer.class() != manga::BALLOON
            || !info.style.visible
            || info.style.opacity <= 0.
            || doc::folders_around(arena, info.id).iter().any(|folder| {
                arena.get_by_id(*folder).is_ok_and(|entity| {
                    let style = LayerStyle::of(entity);
                    !style.visible || style.opacity <= 0.
                })
            })
        {
            continue;
        }
        let Some(data) = layer.property(manga::SHAPES).and_then(Value::as_str) else {
            continue;
        };
        let line = layer
            .property(manga::LINE)
            .and_then(Value::as_f64)
            .unwrap_or(3.) as f32;
        let [x, y] = info.style.offset.map(|n| n as f32);
        let delta = vec2(x - dx, y - dy);
        for shape in manga::decode_shapes(data).iter().rev() {
            let Some(bounds) = shape.balloon() else {
                continue;
            };
            if !rect(bounds).translate(delta).contains(anchor) {
                continue;
            }
            let frame = interior(shape, line)?.translate(delta);
            return frame.contains(anchor).then_some(Balloon {
                layer: info.id,
                revision: info.revision,
                frame,
            });
        }
    }
    None
}

#[derive(Clone, Copy, Debug)]
pub(super) struct Target {
    pub balloon: Option<Balloon>,
    pub use_balloon: bool,
    pub padding: f32,
    pub size: Vec2,
    pub minimum: f32,
    pub shrink: bool,
}

impl Target {
    pub fn new(arena: &Arena, entry: &Entry) -> Self {
        let balloon = balloon(arena, entry);
        let ink = entry
            .original_box
            .or_else(|| entry.measured.and_then(|m| m.bounds))
            .map(rect)
            .filter(|r| usable(*r))
            .map_or_else(
                || {
                    // With no measured ink, reserve a couple of lines in the layer's own type size.
                    let em = entry.draft.size.max(1.);
                    let width = em * 4.;
                    let height = em * 2.;
                    if entry.draft.vertical {
                        vec2(height, width)
                    } else {
                        vec2(width, height)
                    }
                },
                |r| {
                    let anchor = Pos2::from(entry.draft.at);
                    if entry.draft.center {
                        (r.max - anchor).max(anchor - r.min) * 2.
                    } else {
                        let width = if entry.draft.vertical {
                            anchor.x - r.left()
                        } else {
                            r.right() - anchor.x
                        };
                        vec2(width, r.bottom() - anchor.y).max(r.size())
                    }
                },
            );
        Self {
            balloon,
            use_balloon: balloon.is_some() && entry.draft.path.is_empty(),
            padding: 4.,
            size: vec2((ink.x + 12.).ceil().max(24.), (ink.y + 12.).ceil().max(24.)),
            minimum: 12.,
            shrink: false,
        }
    }

    pub fn frame(self, entry: &Entry) -> Rect {
        if self.use_balloon
            && let Some(balloon) = self.balloon
        {
            return balloon.frame.shrink(self.padding);
        }
        let anchor = Pos2::from(entry.draft.at);
        if entry.draft.center {
            Rect::from_center_size(anchor, self.size)
        } else {
            let left = if entry.draft.vertical {
                anchor.x - self.size.x
            } else {
                anchor.x
            };
            Rect::from_min_size(pos2(left, anchor.y), self.size)
        }
    }

    pub fn matches(self, arena: &Arena, entry: &Entry) -> bool {
        !self.use_balloon || self.balloon.is_some() && self.balloon == balloon(arena, entry)
    }
}

#[derive(Clone, Copy, Debug)]
pub(super) struct Review {
    pub measure: TextMeasure,
    pub size: f32,
    pub frame: Rect,
    pub clipped: bool,
    pub overset: bool,
    pub small: bool,
    pub font_missing: bool,
    pub font_pending: bool,
}

impl Review {
    pub fn safe(self, fitting: bool) -> bool {
        !self.clipped
            && self
                .measure
                .bounds
                .is_some_and(|bounds| usable(rect(bounds)))
            && self.size.is_finite()
            && self.size > 0.
            && self.measure.missing == 0
            && !self.font_missing
            && (!fitting || (!self.overset && !self.small))
    }
}

/// Probe actual outlines including ruby, rules and overhangs. A failed
/// search displays the smallest allowed candidate and never stages it.
pub(super) fn review(entry: &Entry, text: &Lettering, target: Target) -> Review {
    let frame = target.frame(entry);
    let page = visible(entry);
    let mut spec = text.spec();
    let runs = text.runs();
    let mut measure = |size| {
        spec.size = size;
        let result = measure_runs(&spec, &runs);
        let bounds = result.bounds.map(rect).filter(|r| usable(*r));
        let clipped = bounds.is_some_and(|ink| !page.contains_rect(ink));
        let overset = bounds.is_none_or(|ink| !usable(frame) || !frame.contains_rect(ink));
        Review {
            measure: result,
            size,
            frame,
            clipped,
            overset,
            small: size < target.minimum,
            font_missing: false,
            font_pending: false,
        }
    };
    let mut result = measure(text.size);
    let bundled = ["", sue_wm::fonts::SANS, sue_wm::fonts::MONO]
        .iter()
        .any(|font| text.font.eq_ignore_ascii_case(font));
    result.font_pending = !bundled && !sue_wm::fonts::ready();
    result.font_missing =
        !bundled && (result.font_pending || sue_wm::fonts::find(&text.font).is_none());
    if !target.shrink
        || result.safe(true)
        || result.font_missing
        || result.measure.missing > 0
        || result.measure.bounds.is_none()
        || !text.path.is_empty()
        || text.size <= target.minimum
    {
        return result;
    }
    let mut best = measure(target.minimum);
    if !best.safe(true) {
        return best;
    }
    let mut upper = text.size;
    // A first estimate from the ink ratio often fits within a tenth
    // of a pixel. Always verify it with the real glyphs. Spend fewer
    // outline passes on very long passages while a size field is dragged.
    if let Some(ink) = result.measure.bounds.map(rect).filter(|r| usable(*r)) {
        let room = frame.intersect(page);
        let ratio = (room.width() / ink.width()).min(room.height() / ink.height());
        let estimate = (ratio * text.size - 0.05).clamp(best.size, upper);
        if estimate > best.size && estimate < upper {
            let sample = measure(estimate);
            if sample.safe(true) {
                best = sample;
                upper = upper.min(estimate + 0.3);
            } else {
                upper = estimate
            }
        }
    }
    let passes = match text.content.len() {
        0..=512 => 12,
        513..=4096 => 7,
        _ => 4,
    };
    for _ in 0..passes {
        if upper - best.size < 0.1 {
            break;
        }
        let probe = measure((upper + best.size) * 0.5);
        if probe.safe(true) {
            best = probe;
        } else {
            upper = probe.size;
        }
    }
    best
}
