//! Source windows for a full-detail World shot. Split the output, never
//! the lens or the triangle list. A transformed model may need an entirely
//! different set of source pixels from the one under the same camera.

use super::{FrameView, Layer, Shot, Window, model};
use sue_core::EntityId;

#[derive(Clone, Copy)]
pub(super) struct Limits {
    pub(super) working: usize,
    pub(super) retained: usize,
}

pub(super) const LIMITS: Limits = Limits {
    working: model::WORKING,
    retained: model::RETAINED,
};

impl Limits {
    pub(super) fn exceeded(self, area: Window, models: usize) -> bool {
        area.pixels() > self.working.min(self.retained / models)
    }
}

pub(super) struct Request {
    pub(super) keep: Window,
    pub(super) projected: bool,
}

pub(super) struct Plan<'a> {
    limits: Limits,
    // One slot per model, including an empty intersection. Keep the full
    // source list intact for sheets, tie breaks and shared lighting.
    pub(super) windows: Vec<Option<Request>>,
    // A single-source shot can hand its one mesh directly to the renderer.
    pub(super) prepared: Option<model::Placed<'a>>,
}

impl<'a> Plan<'a> {
    pub(super) fn new(limits: Limits) -> Self {
        Self {
            limits,
            windows: Vec::new(),
            prepared: None,
        }
    }

    pub(super) fn fit(
        &mut self,
        shot: &Shot<'a>,
        frame: Option<&FrameView>,
        layers: &[(EntityId, Layer<'a>, bool)],
        area: Window,
        probe: Option<[f32; 2]>,
        cull: bool,
    ) -> Option<bool> {
        let limits = self.limits;
        let full = Window::full(shot.size);
        let models = layers.iter().filter(|(_, _, model)| *model);
        let mut total = 0usize;
        for (_, layer, _) in models.clone() {
            // A folded pin warp can require scanning every destination
            // pixel. Defer that scan on oversized parents. A full source
            // is conservative and can still fit after projection.
            let bent = layer.motion.is_some() && layer.affine.is_none();
            let wide = area == full || (bent && area.pixels() > limits.working);
            let source = if wide && probe.is_none() {
                Some(full)
            } else {
                area.source(layer, shot.size, probe)
            };
            self.windows.push(source.map(|keep| {
                total = total.saturating_add(keep.pixels());
                Request {
                    keep,
                    projected: false,
                }
            }));
        }

        let mut remaining = limits.retained;
        for ((id, _, _), slot) in models.zip(&mut self.windows) {
            let Some(request) = slot else {
                continue;
            };
            let keep = request.keep;
            if cull && probe.is_none() {
                let mut projected = shot.projected.borrow_mut();
                // Measure an additional model only while an upper bound
                // is too expensive. Reuse any known rectangle in children.
                let large =
                    total > limits.retained || keep.padded(shot.size).pixels() > limits.working;
                if large
                    && let std::collections::hash_map::Entry::Vacant(entry) = projected.entry(*id)
                {
                    let entity = shot.arena.get_by_id(*id).ok()?;
                    let view = model::view(entity, frame, &shot.view, 1);
                    let bounds = if view.floor {
                        Some(full)
                    } else if let Some(placed) =
                        model::placed(shot.arena, entity, frame, &shot.place(*id)?)
                    {
                        let bounds = model::crop(&placed.0, &view, shot.size, full, None);
                        if layers.len() == 1 {
                            self.prepared = Some(placed);
                        }
                        bounds
                    } else {
                        None
                    };
                    entry.insert(bounds);
                }
                if let Some(&bounds) = projected.get(id) {
                    let crop = bounds.and_then(|bounds| keep.intersection(bounds));
                    total = total.saturating_sub(keep.pixels() - crop.map_or(0, Window::pixels));
                    let Some(crop) = crop else {
                        *slot = None;
                        continue;
                    };
                    request.keep = crop;
                    request.projected = true;
                }
            }
            // The estimate above only decides when to measure. Reserve
            // every retained pixel and check every padded workspace here.
            let keep = request.keep;
            if keep.padded(shot.size).pixels() > limits.working || keep.pixels() > remaining {
                return Some(false);
            }
            remaining -= keep.pixels();
        }
        Some(true)
    }
}

impl Window {
    fn intersection(self, other: Self) -> Option<Self> {
        let keep = Self {
            x: self.x.max(other.x),
            y: self.y.max(other.y),
            right: self.right.min(other.right),
            bottom: self.bottom.min(other.bottom),
        };
        (keep.x < keep.right && keep.y < keep.bottom).then_some(keep)
    }

    pub(super) fn pixels(self) -> usize {
        (self.right - self.x) * (self.bottom - self.y)
    }

    // Occlusion reaches 48 px and passes through two radius-2 blurs.
    // The 20 px maximum outline, its depth lookup and the floor filter
    // all have shorter independent footprints.
    pub(super) fn padded(self, [w, h]: [u32; 2]) -> Self {
        const PAD: usize = 56;
        Self {
            x: self.x.saturating_sub(PAD),
            y: self.y.saturating_sub(PAD),
            right: (self.right + PAD).min(w as usize),
            bottom: (self.bottom + PAD).min(h as usize),
        }
    }

    pub(super) fn halves(self) -> Option<[Self; 2]> {
        let (w, h) = (self.right - self.x, self.bottom - self.y);
        if w >= h && w > 1 {
            let x = self.x + w / 2;
            Some([Self { right: x, ..self }, Self { x, ..self }])
        } else if h > 1 {
            let y = self.y + h / 2;
            Some([Self { bottom: y, ..self }, Self { y, ..self }])
        } else {
            None
        }
    }

    pub(super) fn source(
        self,
        layer: &Layer<'_>,
        size: [u32; 2],
        probe: Option<[f32; 2]>,
    ) -> Option<Self> {
        let [w, h] = size.map(|n| n as f32);
        let (mut left, mut top, mut right, mut bottom) = (
            f32::INFINITY,
            f32::INFINITY,
            f32::NEG_INFINITY,
            f32::NEG_INFINITY,
        );
        if let Some(probe) = probe {
            let ([x, y], opacity) = layer.locate(probe);
            if opacity <= 0. || !(0.0..w).contains(&x) || !(0.0..h).contains(&y) {
                return None;
            }
            (left, top, right, bottom) = (x, y, x, y);
        } else if let Some(motion) = &layer.motion {
            let [ox, oy] = layer.offset;
            let at = |col: usize, row: usize| {
                let [u, v] = motion.at([col as f32 + 0.5, row as f32 + 0.5]);
                [u - ox, v - oy]
            };
            let mut include = |[x, y]: [f32; 2]| {
                left = left.min(x);
                top = top.min(y);
                right = right.max(x);
                bottom = bottom.max(y);
            };
            // An affine map is monotone in each coordinate. Use the same
            // f32 operations as locate() at the extreme pixel centers.
            // Keep even exterior corners: a rotated window can span the
            // whole picture with every corner outside it.
            let corners = layer.affine.map(|_| {
                [
                    at(self.x, self.y),
                    at(self.x, self.bottom - 1),
                    at(self.right - 1, self.y),
                    at(self.right - 1, self.bottom - 1),
                ]
            });
            if let Some(points) = corners.filter(|p| p.iter().flatten().all(|n| n.is_finite())) {
                for point in points {
                    include(point);
                }
            } else {
                // A pin warp can fold inside a tile. Sample the exact grid
                // for bends and whenever the corner arithmetic overflowed.
                for row in self.y..self.bottom {
                    for col in self.x..self.right {
                        let [x, y] = at(col, row);
                        if (0.0..w).contains(&x) && (0.0..h).contains(&y) {
                            include([x, y]);
                        }
                    }
                }
            }
        } else {
            let [ox, oy] = layer.offset;
            left = self.x as f32 + 0.5 - ox;
            top = self.y as f32 + 0.5 - oy;
            right = self.right as f32 - 0.5 - ox;
            bottom = self.bottom as f32 - 0.5 - oy;
        }
        if left >= w || top >= h || right < 0. || bottom < 0. {
            return None;
        }
        // Retain the containing depth and every bilinear tap, even when
        // a sample is exactly on a source texel boundary.
        Some(Self {
            x: (left as usize).saturating_sub(1),
            y: (top as usize).saturating_sub(1),
            right: (right.min(w) as usize + 2).min(size[0] as usize),
            bottom: (bottom.min(h) as usize + 2).min(size[1] as usize),
        })
    }
}
