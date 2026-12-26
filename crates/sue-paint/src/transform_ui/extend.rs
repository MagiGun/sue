//! A placed image often occupies a fraction of its page. Bending its
//! edges must keep the new pixels, including those outside the canvas.
//! Compute the destination before allocating, and keep the original in
//! the same transaction as both coordinates.

use super::{
    AppletContext, Lattice, Part, Quad, RasterTile2D, SuePaint, TransformSession, doc, transform,
};
use crate::studio::WarpSession;
use crate::warp;
use sue_core::EntityId;

/// Coordinates of a replacement raster in the original layer.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Frame {
    pub(super) origin: [i64; 2],
    pub(super) size: [u32; 2],
}

impl Frame {
    pub(super) fn new(size: [u32; 2]) -> Self {
        Self {
            origin: [0; 2],
            size,
        }
    }

    /// The original rectangle stays so an untouched area, including the
    /// layer's transparent border, never disappears. Bound the added work.
    pub(super) fn around(
        size: [u32; 2],
        points: impl IntoIterator<Item = [f32; 2]>,
    ) -> Result<Self, ()> {
        let mut low = [0_i64; 2];
        let mut high = size.map(i64::from);
        for point in points {
            for axis in 0..2 {
                let v = point[axis];
                if !v.is_finite() {
                    return Err(());
                }
                low[axis] = low[axis].min(v.floor() as i64);
                high[axis] = high[axis].max(v.ceil() as i64);
            }
        }
        if low == [0; 2] && high == size.map(i64::from) {
            return Ok(Self::new(size));
        }
        let side = |axis: usize| {
            let extent = high[axis].checked_sub(low[axis]).ok_or(())?;
            if !(1..=16_384).contains(&extent) {
                return Err(());
            }
            Ok(extent as u32)
        };
        let [w, h] = [side(0)?, side(1)?];
        if w * h > 48 * 1024 * 1024 {
            return Err(());
        }
        Ok(Self {
            origin: low,
            size: [w, h],
        })
    }

    fn point(self, [x, y]: [f32; 2]) -> [f32; 2] {
        [x - self.origin[0] as f32, y - self.origin[1] as f32]
    }

    fn pad(self, pixels: &[u8], [w, h]: [u32; 2]) -> Vec<u8> {
        let mut out = vec![0; self.size[0] as usize * self.size[1] as usize * 4];
        let [dx, dy] = self.origin.map(|v| (-v) as usize);
        let stride = w as usize * 4;
        for row in 0..h as usize {
            let at = ((row + dy) * self.size[0] as usize + dx) * 4;
            out[at..at + stride].copy_from_slice(&pixels[row * stride..(row + 1) * stride]);
        }
        out
    }

    fn commit(
        self,
        cx: &mut AppletContext<'_>,
        layer: EntityId,
        offset: [i64; 2],
        before: &[u8],
        after: Vec<u8>,
        label: &str,
    ) {
        use sue_core::txn::{Batch, ReplaceComponent, SetProperty};
        // Preview is temporary. ReplaceComponent must retain the original
        // bytes, never a snapshot of an intermediate handle drag.
        restore(cx, layer, before);
        let [w, h] = self.size;
        let Ok(grown) = RasterTile2D::from_bytes(w, h, sue_core::PixelFormat::Rgba8, after) else {
            cx.fail(tr!("transform-limit"));
            return;
        };
        let edit = Batch::new(label.to_owned())
            .then(ReplaceComponent::new(layer, grown, label))
            .then(SetProperty::new(
                layer,
                sue_model::picture::X,
                offset[0].saturating_add(self.origin[0]),
            ))
            .then(SetProperty::new(
                layer,
                sue_model::picture::Y,
                offset[1].saturating_add(self.origin[1]),
            ));
        SuePaint::apply(cx, edit);
    }
}

fn restore(cx: &mut AppletContext<'_>, layer: EntityId, before: &[u8]) {
    if let Some(bytes) = doc::raster_mut(&mut cx.world.arena, layer)
        .and_then(RasterTile2D::bytes_mut)
        .filter(|bytes| bytes.len() == before.len())
    {
        bytes.copy_from_slice(before);
    }
}

impl Part {
    /// Only the lifted pixels are sampled. A second, layer-sized copy of
    /// the piece would be particularly expensive on large mobile canvases.
    pub(super) fn mesh_pixels(&self, mesh: &Lattice, frame: Frame) -> Vec<u8> {
        let [left, top, _, _] = self.picture_rect();
        let [ox, oy] = self.offset.map(|v| v as f32);
        let from: Vec<_> = mesh.from.iter().map(|[x, y]| [x - left, y - top]).collect();
        let to: Vec<_> = mesh
            .to
            .iter()
            .map(|[x, y]| frame.point([x - ox, y - oy]))
            .collect();
        let faces = warp::lattice_faces([mesh.columns, mesh.rows], &from, &to);
        let mut out = vec![0; frame.size[0] as usize * frame.size[1] as usize * 4];
        warp::draw_bend(
            (&mut out, frame.size),
            (&self.piece, self.piece_size()),
            &faces,
            warp::Interpolation::Smooth,
            false,
        );
        out
    }
}

impl TransformSession {
    pub(super) fn destination(&self, index: usize, quad: &Quad) -> Result<Frame, ()> {
        let part = &self.parts[index];
        if let Some(mesh) = &self.mesh {
            let [ox, oy] = part.offset.map(|v| v as f32);
            Frame::around(part.size, mesh.to.iter().map(|[x, y]| [x - ox, y - oy]))
        } else {
            Frame::around(part.size, self.local_quad(index, quad))
        }
    }

    pub(super) fn exceeds_layer(&self) -> bool {
        let quad = self.quad();
        self.parts
            .iter()
            .enumerate()
            .any(|(i, part)| self.destination(i, &quad) != Ok(Frame::new(part.size)))
    }

    pub(super) fn commit_extended(
        &self,
        cx: &mut AppletContext<'_>,
        index: usize,
        frame: Frame,
        (keep, interpolation): (bool, transform::Interpolation),
        label: &str,
    ) -> bool {
        let part = &self.parts[index];
        if frame == Frame::new(part.size) {
            return false;
        }
        let mut base = frame.pad(part.base(keep), part.size);
        let after = if let Some(mesh) = &self.mesh {
            let bent = part.mesh_pixels(mesh, frame);
            super::over_into(&mut base, &bent);
            base
        } else {
            let quad = self
                .local_quad(index, &self.quad())
                .map(|point| frame.point(point));
            transform::place_with(
                &base,
                frame.size[0],
                frame.size[1],
                &part.piece,
                part.piece_size(),
                &quad,
                interpolation,
            )
        };
        frame.commit(cx, part.layer, part.offset, &part.before, after, label);
        true
    }
}

impl SuePaint {
    /// A pin can carry part or all of the original beyond an image edge.
    /// Project the same triangles as the preview in the grown frame.
    pub(crate) fn finish_extended_warp(
        &mut self,
        cx: &mut AppletContext<'_>,
        session: &mut WarpSession,
    ) -> bool {
        let settings = &self.transform_prefs.puppet;
        if !session.changed() {
            return false;
        }
        let fixed = session.fixed_faces(settings.keep_original);
        let faces = &session.mesh[fixed..];
        let extent = Frame::around(session.size, faces.iter().flat_map(|(_, to)| *to));
        match extent {
            Ok(frame) if frame == Frame::new(session.size) => return false,
            Ok(frame) => {
                let mut after = if settings.keep_original {
                    frame.pad(&session.before, session.size)
                } else if session.selected.is_some() {
                    let mut rest = vec![0; session.before.len()];
                    session.fill_base(&mut rest, false);
                    frame.pad(&rest, session.size)
                } else {
                    vec![0; frame.size[0] as usize * frame.size[1] as usize * 4]
                };
                for (_, to) in &mut session.mesh[fixed..] {
                    *to = to.map(|p| frame.point(p));
                }
                warp::draw_bend(
                    (&mut after, frame.size),
                    (session.source(), session.size),
                    &session.mesh[fixed..],
                    settings.interpolation,
                    true,
                );
                frame.commit(
                    cx,
                    session.layer,
                    session.offset,
                    &session.before,
                    after,
                    &session.label,
                );
            }
            Err(()) => {
                restore(cx, session.layer, &session.before);
                cx.fail(tr!("transform-limit"));
            }
        }
        if let Some(doc) = self.doc_mut() {
            doc.compositor
                .refresh(&cx.world.arena, [0, 0, u32::MAX, u32::MAX]);
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn growth_rejects_unrepresentable_or_excessive_frames_before_allocating() {
        let size = [120, 80];
        for p in [
            [f32::NAN, 1.],
            [f32::MAX, 0.],
            [-100_000., 0.],
            [15500., 8500.],
        ] {
            assert!(Frame::around(size, [p]).is_err());
        }
        let frame = Frame::around(size, [[-0.9, -2.2], [125., 81.01]]).unwrap();
        assert_eq!(frame.origin, [-1, -3]);
        assert_eq!(frame.size, [126, 85]);
    }
}
