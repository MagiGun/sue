//! A 3D layer drawn quickly while something on it is dragged (a figure's
//! joint, the object, its body shape, the camera): on a big canvas it is
//! drawn a whole number of times smaller each way and brought up to the
//! canvas smoothly, so a drag keeps up with the pen. The layer's own
//! pixels, drawn when the drag is let go, are never made this way.

use sue_core::RasterTile2D;

use super::{Buffers, View3D, draw, surface};

/// The longest side a quick preview is drawn at, in pixels: a canvas
/// longer than this is drawn as many times smaller each way as brings
/// its longest side to this or under. At 1600 by 1200 nothing changes;
/// at 4000 by 3000 the preview is drawn at 2000 by 1500.
pub const LONGEST: u32 = 2000;

/// A quick preview of a 3D layer: the layer drawn [`Self::shrink`] times
/// smaller each way, and where on it anything was drawn.
#[derive(Clone, Debug)]
pub struct Quick {
    small: RasterTile2D,
    shrink: u32,
    /// The canvas's size.
    size: [u32; 2],
    /// Where anything but clear lies on the small drawing, `[x0, y0, x1,
    /// y1]`.
    region: [u32; 4],
    /// An empty pixel: clear, in the lines' color.
    clear: [u8; 4],
}

impl Quick {
    /// How many times smaller each way a quick preview of a `size`
    /// canvas is drawn (see [`LONGEST`]).
    #[must_use]
    pub fn shrink_for(size: [u32; 2]) -> u32 {
        size[0].max(size[1]).div_ceil(LONGEST).max(1)
    }

    /// `view` as a quick preview of a `size` canvas sees: drawn quickly,
    /// as many times smaller as [`Self::shrink_for`] says, its lines as
    /// much thinner so they come out as wide on the canvas.
    #[must_use]
    pub fn view(view: &View3D, size: [u32; 2]) -> View3D {
        let shrink = Self::shrink_for(size);
        View3D {
            fast: true,
            shrink,
            line_width: if shrink > 1 {
                view.line_width / shrink as f32
            } else {
                view.line_width
            },
            ..*view
        }
    }

    /// The layer's pixels from `buffers`, which `view` (one
    /// [`Self::view`] made) rendered for a `size` canvas.
    #[must_use]
    pub fn draw(buffers: &Buffers, view: &View3D, size: [u32; 2]) -> Option<Self> {
        let small = draw(buffers, view)?;
        // As `draw` reaches: the drawn part and the lines round it.
        let reach = if view.style > 0 {
            view.line_width.ceil().max(0.0) as u32 + 3
        } else {
            0
        };
        let [w, h] = buffers.size;
        let [x0, y0, x1, y1] = buffers.region;
        let region = [
            x0.saturating_sub(reach),
            y0.saturating_sub(reach),
            (x1 + reach).min(w),
            (y1 + reach).min(h),
        ];
        Some(Self {
            small,
            shrink: view.shrink.max(1),
            size,
            region,
            clear: [
                view.line_color[0],
                view.line_color[1],
                view.line_color[2],
                0,
            ],
        })
    }

    /// How many times smaller each way it was drawn.
    #[must_use]
    pub fn shrink(&self) -> u32 {
        self.shrink
    }

    /// The drawing as it was drawn, smaller.
    #[must_use]
    pub fn small(&self) -> &RasterTile2D {
        &self.small
    }

    /// Where on the canvas anything but clear lies once it is brought up
    /// to it, `[x0, y0, x1, y1]` (empty when nothing does).
    #[must_use]
    pub fn rect(&self) -> [u32; 4] {
        let [x0, y0, x1, y1] = self.region;
        if x1 <= x0 || y1 <= y0 {
            return [0; 4];
        }
        let s = self.shrink;
        // A pixel of the canvas mixes the small pixels round its middle,
        // so the drawn part reaches one small pixel further each way.
        let grow = if s > 1 { s } else { 0 };
        [
            (x0 * s).saturating_sub(grow).min(self.size[0]),
            (y0 * s).saturating_sub(grow).min(self.size[1]),
            (x1 * s + grow).min(self.size[0]),
            (y1 * s + grow).min(self.size[1]),
        ]
    }

    /// Puts the preview into `into`, the RGBA pixels of a canvas of its
    /// size, brought up smoothly (each pixel the small drawing at the
    /// pixel's middle, mixed from the four small pixels round it with
    /// their colors weighed by how opaque they are). Only the part
    /// anything is drawn on and `shown`, where the last preview drew,
    /// are written: the rest of the canvas must already be clear. When
    /// `shown` is unknown (the first preview of a drag) the part of
    /// `into` that is not clear is looked for first. Answers the
    /// rectangle of the pixels that changed, `None` when none did.
    pub fn put(&self, into: &mut [u8], shown: Option<[u32; 4]>) -> Option<[u32; 4]> {
        let [w, h] = self.size;
        if into.len() != w as usize * h as usize * 4 {
            return None;
        }
        let rect = self.rect();
        let shown = shown.unwrap_or_else(|| self.drawn_part(into));
        let union = match (empty(rect), empty(shown)) {
            (true, true) => return None,
            (true, false) => shown,
            (false, true) => rect,
            (false, false) => [
                rect[0].min(shown[0]),
                rect[1].min(shown[1]),
                rect[2].max(shown[2]),
                rect[3].max(shown[3]),
            ],
        };
        let [ux0, uy0, ux1, uy1] = union.map(|value| value as usize);
        let (ux1, uy1) = (ux1.min(w as usize), uy1.min(h as usize));
        if ux1 <= ux0 || uy1 <= uy0 {
            return None;
        }
        let stride = w as usize * 4;
        let small = self.small.bytes()?;
        let [sw, sh] = [self.small.width() as usize, self.small.height() as usize];
        let s = self.shrink as usize;
        let inside = |x: usize, y: usize| {
            x >= rect[0] as usize
                && x < rect[2] as usize
                && y >= rect[1] as usize
                && y < rect[3] as usize
        };
        // Each column's two small columns and the weight of the second,
        // worked once.
        let taps = |count: usize, small_count: usize| -> Vec<(usize, usize, f32)> {
            (0..count)
                .map(|x| {
                    let at = ((x as f32 + 0.5) / s as f32 - 0.5).max(0.0);
                    let first = (at.floor() as usize).min(small_count.saturating_sub(1));
                    let second = (first + 1).min(small_count.saturating_sub(1));
                    (first, second, at - first as f32)
                })
                .collect()
        };
        let columns = if s > 1 {
            taps(w as usize, sw)
        } else {
            Vec::new()
        };
        let rows = if s > 1 {
            taps(h as usize, sh)
        } else {
            Vec::new()
        };
        let clear = self.clear;
        // The columns each row changed in, worked out as it is written.
        let changed: Vec<std::sync::Mutex<[usize; 2]>> = (uy0..uy1)
            .map(|_| std::sync::Mutex::new([usize::MAX, 0]))
            .collect();
        surface::in_bands(
            &mut into[uy0 * stride..uy1 * stride],
            stride,
            |first, band| {
                for (row, out) in band.chunks_mut(stride).enumerate() {
                    let y = uy0 + first + row;
                    let (mut left, mut right) = (usize::MAX, 0);
                    for x in ux0..ux1 {
                        let pixel = if !inside(x, y) {
                            clear
                        } else if s == 1 {
                            let at = (y * sw + x) * 4;
                            [small[at], small[at + 1], small[at + 2], small[at + 3]]
                        } else {
                            let (c0, c1, fx) = columns[x];
                            let (r0, r1, fy) = rows[y];
                            let mut sum = [0.0_f32; 4];
                            for (sy, wy) in [(r0, 1.0 - fy), (r1, fy)] {
                                for (sx, wx) in [(c0, 1.0 - fx), (c1, fx)] {
                                    let weight = wx * wy;
                                    let at = (sy * sw + sx) * 4;
                                    let alpha = f32::from(small[at + 3]) * weight;
                                    sum[0] += f32::from(small[at]) * alpha;
                                    sum[1] += f32::from(small[at + 1]) * alpha;
                                    sum[2] += f32::from(small[at + 2]) * alpha;
                                    sum[3] += alpha;
                                }
                            }
                            let alpha = sum[3].round().min(255.0) as u8;
                            if alpha == 0 {
                                clear
                            } else {
                                let k = 1.0 / sum[3];
                                [
                                    (sum[0] * k).round().min(255.0) as u8,
                                    (sum[1] * k).round().min(255.0) as u8,
                                    (sum[2] * k).round().min(255.0) as u8,
                                    alpha,
                                ]
                            }
                        };
                        let old = &mut out[x * 4..x * 4 + 4];
                        if *old != pixel {
                            old.copy_from_slice(&pixel);
                            left = left.min(x);
                            right = x + 1;
                        }
                    }
                    if let Ok(mut columns) = changed[first + row].lock() {
                        *columns = [left, right];
                    }
                }
            },
        );
        let (mut x0, mut y0, mut x1, mut y1) = (usize::MAX, usize::MAX, 0, 0);
        for (row, columns) in changed.iter().enumerate() {
            let [left, right] = *columns
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            if right > left {
                x0 = x0.min(left);
                x1 = x1.max(right);
                y0 = y0.min(uy0 + row);
                y1 = uy0 + row + 1;
            }
        }
        (y1 > y0).then(|| [x0, y0, x1, y1].map(|value| value as u32))
    }

    /// The part of `into` (a canvas of this preview's size) that is not
    /// clear, `[x0, y0, x1, y1]`.
    fn drawn_part(&self, into: &[u8]) -> [u32; 4] {
        let stride = self.size[0] as usize * 4;
        let clear = self.clear;
        let (mut x0, mut y0, mut x1, mut y1) = (usize::MAX, usize::MAX, 0, 0);
        for (y, row) in into.chunks(stride).enumerate() {
            let pixels = row.as_chunks::<4>().0;
            let Some(left) = pixels.iter().position(|pixel| *pixel != clear) else {
                continue;
            };
            let right = pixels
                .iter()
                .rposition(|pixel| *pixel != clear)
                .map_or(left + 1, |at| at + 1);
            x0 = x0.min(left);
            x1 = x1.max(right);
            y0 = y0.min(y);
            y1 = y + 1;
        }
        if y1 > y0 {
            [x0, y0, x1, y1].map(|value| value as u32)
        } else {
            [0; 4]
        }
    }
}

/// `true` when rectangle `rect` holds no pixel.
fn empty(rect: [u32; 4]) -> bool {
    rect[2] <= rect[0] || rect[3] <= rect[1]
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::figure;
    use crate::three::{Placement, render_model};

    /// A drawing figure drawn on a `size` canvas as `view` sees it.
    fn drawn(view: &View3D, size: [u32; 2]) -> Buffers {
        let model = figure::new_model("Figure");
        render_model(&model, view, size, &Placement::of(&model)).unwrap()
    }

    /// The quick preview of `view` on a `size` canvas, put on a clear
    /// canvas.
    fn preview(view: &View3D, size: [u32; 2]) -> Vec<u8> {
        let quick = Quick::view(view, size);
        let drawn = Quick::draw(&drawn(&quick, size), &quick, size).unwrap();
        let mut into = vec![0_u8; size[0] as usize * size[1] as usize * 4];
        drawn.put(&mut into, None);
        into
    }

    /// Where the opaque part of `pixels` lies on average, weighed by
    /// how opaque each pixel is.
    fn middle(pixels: &[u8], width: usize) -> [f64; 2] {
        let (mut sum, mut x, mut y) = (0.0, 0.0, 0.0);
        for (at, pixel) in pixels.chunks(4).enumerate() {
            let alpha = f64::from(pixel[3]);
            sum += alpha;
            x += alpha * ((at % width) as f64 + 0.5);
            y += alpha * ((at / width) as f64 + 0.5);
        }
        [x / sum, y / sum]
    }

    #[test]
    fn a_big_canvas_is_previewed_smaller_and_a_small_one_whole() {
        assert_eq!(Quick::shrink_for([1600, 1200]), 1);
        assert_eq!(Quick::shrink_for([2000, 2000]), 1);
        assert_eq!(Quick::shrink_for([4000, 3000]), 2);
        assert_eq!(Quick::shrink_for([2894, 4093]), 3);
        let view = Quick::view(&View3D::default(), [4000, 3000]);
        assert!(view.fast);
        assert_eq!(view.grid([4000, 3000]), [2000, 1500]);
        assert_eq!(view.grid([4001, 3001]), [2001, 1501]);
        assert!((view.line_width - 1.0).abs() < 1e-6, "lines as wide");
    }

    #[test]
    fn the_preview_lies_where_the_whole_canvas_drawn_quickly_does() {
        // Odd sizes too, so the canvas's edge falls inside a small pixel.
        for size in [[2400, 1800], [2894, 4093], [4001, 2999]] {
            let view = crate::three::figure_view(figure::Kind::Body);
            let fast = View3D { fast: true, ..view };
            let whole = draw(&drawn(&fast, size), &fast).unwrap();
            let whole = whole.bytes().unwrap();
            let quick = preview(&view, size);
            let width = size[0] as usize;
            let [a, b] = [middle(whole, width), middle(&quick, width)];
            assert!(
                (a[0] - b[0]).abs() < 0.25 && (a[1] - b[1]).abs() < 0.25,
                "{size:?}: whole {a:?}, quick {b:?}"
            );
            // As much is covered.
            let cover =
                |pixels: &[u8]| -> f64 { pixels.chunks(4).map(|pixel| f64::from(pixel[3])).sum() };
            let ratio = cover(&quick) / cover(whole);
            assert!((0.98..1.02).contains(&ratio), "{size:?}: {ratio}");
            // Nothing lies on the canvas's edge that should not.
            let edge = |pixels: &[u8]| {
                let w = width * 4;
                pixels[..w]
                    .iter()
                    .chain(&pixels[pixels.len() - w..])
                    .any(|b| *b != 0)
            };
            assert_eq!(edge(&quick), edge(whole), "{size:?}: edges");
        }
    }

    #[test]
    fn a_small_canvas_is_previewed_as_drawn_quickly() {
        let size = [640, 480];
        let view = View3D {
            style: 2,
            ..View3D::default()
        };
        let fast = View3D { fast: true, ..view };
        let quick = draw(&drawn(&fast, size), &fast).unwrap();
        assert!(preview(&view, size) == quick.bytes().unwrap());
    }

    #[test]
    fn a_preview_put_over_the_last_leaves_nothing_of_it() {
        let size = [2400, 1800];
        let first = View3D {
            style: 2,
            ..View3D::default()
        };
        let second = View3D {
            yaw: first.yaw + 70.0,
            pan: [0.6, -0.3],
            ..first
        };
        let quick = |view: &View3D| {
            let quick = Quick::view(view, size);
            Quick::draw(&drawn(&quick, size), &quick, size).unwrap()
        };
        let (one, two) = (quick(&first), quick(&second));
        // Over the fine render (a whole canvas looked through first),
        // then over the first preview (only where that one drew).
        let fine = draw(&drawn(&first, size), &first).unwrap();
        let mut into = fine.bytes().unwrap().to_vec();
        let changed = one.put(&mut into, None);
        assert!(changed.is_some());
        let changed = two.put(&mut into, Some(one.rect()));
        assert!(changed.is_some());
        assert!(into == preview(&second, size), "as if put on clear");
        // Again: nothing changes.
        assert_eq!(two.put(&mut into, Some(two.rect())), None);
    }
}
