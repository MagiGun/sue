//! The live preview and delivery renderer share the transition sampler.

use super::{Arena, Blend, Board, EntityId, Frame, Transition, setup, timeline};
use crate::composite::{self, FrameView, RenderOptions};
use sue_core::{PixelFormat, RasterTile2D, Time};

impl Blend {
    /// The last pure outgoing and first pure incoming images are outside
    /// the overlap. A one-frame dissolve therefore has equal weights.
    fn row(self, incoming: &mut [u8], outgoing: &[u8], left: usize, width: u32) {
        match self.transition {
            Transition::Dissolve => {
                let old = self.denominator - self.step;
                for (dst, &src) in incoming.iter_mut().zip(outgoing) {
                    *dst = ((u32::from(*dst) * self.step
                        + u32::from(src) * old
                        + self.denominator / 2)
                        / self.denominator) as u8;
                }
            }
            Transition::Wipe => {
                let x = (u64::from(width) * u64::from(self.step) + u64::from(self.denominator / 2))
                    / u64::from(self.denominator);
                let start = (x as usize).saturating_sub(left).min(incoming.len() / 4) * 4;
                incoming[start..].copy_from_slice(&outgoing[start..]);
            }
        }
    }
}

impl Frame {
    fn view(self, arena: &Arena, holder: EntityId, frame: u32) -> Option<FrameView> {
        let sequence = timeline(arena, holder)?;
        Some(setup::frame_on(
            arena,
            self.picture,
            sequence,
            frame,
            None,
            Some(self.camera),
        ))
    }

    /// Sample the timeline's exposure sheet, camera and crop without
    /// switching timelines. Includes any overlapping panel.
    #[must_use]
    pub fn render(self, arena: &Arena, max: [u32; 2]) -> Option<(Vec<u8>, [u32; 2])> {
        let output = setup::OutputFrame::of(arena, self.picture).map(|frame| frame.rect());
        let sample = |holder, frame| {
            let view = self.view(arena, holder, frame)?;
            composite::preview_frame(arena, self.picture, max, &view, output)
        };
        let (mut pixels, size) = sample(self.holder, self.frame)?;
        if let Some(blend) = self.blend {
            let (previous, other) = sample(blend.holder, blend.frame)?;
            if size != other || size[0] == 0 {
                return None;
            }
            let stride = size[0] as usize * 4;
            for (row, old) in pixels.chunks_mut(stride).zip(previous.chunks(stride)) {
                blend.row(row, old, 0, size[0]);
            }
        }
        Some((pixels, size))
    }
}

/// Match the movie encoder's white background before blending, including
/// transparent pixels and the part of an output frame beyond the canvas.
fn over_white(pixels: &mut [u8]) {
    for pixel in pixels.as_chunks_mut::<4>().0 {
        let alpha = u32::from(pixel[3]);
        if alpha != 255 {
            for color in &mut pixel[..3] {
                *color = ((u32::from(*color) * alpha + 255 * (255 - alpha)) / 255) as u8;
            }
            pixel[3] = 255;
        }
    }
}

impl Board {
    /// Full-size, opaque RGBA8 frames for an animatic. The canvas and the
    /// output must each fit 33,554,432 pixels, including camera work areas.
    /// Each pass retains one output and at most 4 MiB of composited rows.
    #[must_use]
    pub fn full_renderer<'a>(
        &self,
        arena: &'a Arena,
    ) -> Option<([u32; 2], impl FnMut(Frame) -> Option<RasterTile2D> + 'a)> {
        let picture = self.picture;
        let canvas = sue_model::picture::size(arena.get_by_id(picture).ok()?)?;
        let output = setup::OutputFrame::of(arena, picture);
        let size = output.map_or(canvas, |frame| frame.size);
        for [w, h] in [canvas, size] {
            if w == 0
                || h == 0
                || w > 32_767
                || h > 32_767
                || u64::from(w) * u64::from(h) > 33_554_432
            {
                return None;
            }
        }
        let [w, h] = size;
        let [x, y, _, _] = output.map_or([0; 4], |frame| frame.rect());
        let clip = |n: i64, side: u32| n.clamp(0, i64::from(side)) as u32;
        let (x0, x1) = (
            clip(x, canvas[0]),
            clip(x.saturating_add(i64::from(w)), canvas[0]),
        );
        let (y0, y1) = (
            clip(y, canvas[1]),
            clip(y.saturating_add(i64::from(h)), canvas[1]),
        );
        let mut draw = FrameView::export_region_renderer(
            arena,
            picture,
            RenderOptions {
                paper: true,
                drafts: false,
            },
        );
        let render = move |frame: Frame| {
            if frame.picture != picture {
                return None;
            }
            let mut pixels = vec![255; w as usize * h as usize * 4];
            if x0 < x1 && y0 < y1 {
                let left = (i64::from(x0) - x) as usize;
                let stride = (x1 - x0) as usize * 4;
                let rows = 4 * 1024 * 1024 / stride;
                // Keep only a strip of the second shot, even during a
                // dissolve between two full-resolution camera views.
                let mut paint = |view: &FrameView, blend: Option<Blend>| {
                    for first in (y0..y1).step_by(rows) {
                        let end = (first + rows as u32).min(y1);
                        let mut strip = draw(view, [x0, first, x1, end]);
                        over_white(&mut strip);
                        for (sy, row) in (first..end).zip(strip.chunks_exact(stride)) {
                            let dy = (i64::from(sy) - y) as usize;
                            let start = (dy * w as usize + left) * 4;
                            let dst = &mut pixels[start..start + stride];
                            if let Some(blend) = blend {
                                blend.row(dst, row, left, w);
                            } else {
                                dst.copy_from_slice(row);
                            }
                        }
                    }
                };
                let shown = |holder, at| {
                    let mut view = frame.view(arena, holder, at)?;
                    let time = Time::from_frames(at.into(), timeline(arena, holder)?.rate);
                    crate::nodes::finish(arena, picture, Some(time), &mut view);
                    Some(view)
                };
                paint(&shown(frame.holder, frame.frame)?, None);
                if let Some(blend) = frame.blend {
                    paint(&shown(blend.holder, blend.frame)?, Some(blend));
                }
            }
            RasterTile2D::from_bytes(w, h, PixelFormat::Rgba8, pixels).ok()
        };
        Some((size, render))
    }
}
