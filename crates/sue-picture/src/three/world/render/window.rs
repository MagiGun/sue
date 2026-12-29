//! Source windows for a full-detail World shot. Split the output, never
//! the lens or the triangle list. A transformed model may need an entirely
//! different set of source pixels from the one under the same camera.

use super::{Layer, Window};

impl Window {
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
