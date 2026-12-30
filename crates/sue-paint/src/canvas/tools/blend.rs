//! The Blend tool on the canvas: blur, finger tip and copy stamp dabbed
//! along the drag, the whole drag one undo step. Editing a layer's mask,
//! they blend the mask (softening its edge, say), in its own pixels where
//! it sits.

use egui::{Pos2, Rect};
use sue_core::{PixelFormat, RasterTile2D};
use sue_wm::{AppletContext, ArenaEdit};

use super::Press;
use crate::at_depth;
use crate::depth::{Depth, Samples};
use crate::doc;
use crate::studio::{Gesture, SuePaint};
use crate::tools::SubTool;

impl SuePaint {
    /// Copy stamp: Alt and click at `p` (picture pixels) sets where it
    /// copies from.
    pub(super) fn copy_stamp_source(&mut self, p: Pos2, cx: &mut AppletContext<'_>) {
        self.stamp = Some(([p.x, p.y], None));
        cx.notify(tr!("copy-stamp-source-set"));
    }

    /// The Blend tool pressed: a blend drag begins (Copy stamp needs its
    /// source set first). A blender of the brush engine (Blend, Painterly
    /// blender and the rest) is a stroke of the engine on the layer's own
    /// pixels; in a layer mask, which holds only how much shows, it
    /// softens the mask as Blur does.
    pub(super) fn blend_press(&mut self, press: &Press, sub: &SubTool, cx: &mut AppletContext<'_>) {
        let p = press.p;
        // The blend reads and writes the layer where it is kept, not
        // where keyframes show it.
        if self.refuse_keyframed(cx, false) {
            return;
        }
        let info = match self.mask_paintable(&cx.world.arena) {
            Ok(info) => info,
            Err(error) => {
                cx.fail(error);
                return;
            }
        };
        let arena = &cx.world.arena;
        // Editing the mask: the mask is what blends.
        let mask = self
            .docs
            .get(self.active)
            .filter(|doc| doc.mask_edit)
            .and_then(|_| doc::mask_of(arena, info.id))
            .zip(doc::mask_offset(arena, info.id));
        if mask.is_none() && crate::canvas::engine::is_blender(sub) {
            self.engine_press(
                press.pos,
                sub,
                press.modifiers,
                press.viewport,
                press.size,
                cx,
            );
            return;
        }
        let (target, offset) = mask.unwrap_or((info.id, info.style.offset));
        let Some(before) = doc::held(arena, target) else {
            return;
        };
        let work = working(&before);
        let stamp = sub.mode == crate::blend::COPY_STAMP;
        let source = work.clone().filter(|_| stamp);
        if stamp {
            match &mut self.stamp {
                None => {
                    cx.fail(tr!("copy-stamp-needs-source"));
                    return;
                }
                // The first stroke fixes the distance; later ones
                // keep it, as Clip Studio's aligned stamp does.
                Some((source, gap @ None)) => {
                    *gap = Some([source[0] - p.x, source[1] - p.y]);
                }
                Some(_) => {}
            }
        }
        self.gesture = Some(Gesture::Blend {
            layer: target,
            before,
            last: [p.x - offset[0] as f32, p.y - offset[1] as f32],
            since: 0.0,
            offset,
            label: crate::localize(&sub.name),
            work,
            source,
        });
    }

    /// A Blend tool drag to `pos`: dabs every fifth of the brush along the
    /// way, each one reading the pixels as they were before it.
    pub(super) fn blend_drag(
        &mut self,
        pos: Pos2,
        viewport: Rect,
        size: [u32; 2],
        cx: &mut AppletContext<'_>,
    ) {
        let sub = self.toolbox.current().clone();
        let kind = crate::blend::BlendKind::of_mode(sub.mode);
        let Some(view) = self.docs.get(self.active).map(|doc| doc.view) else {
            return;
        };
        let p = view.to_picture(viewport, size, pos);
        let stamp = self.stamp.and_then(|(_, gap)| gap);
        let Some(Gesture::Blend {
            layer,
            before,
            last,
            since,
            offset,
            work,
            source,
            ..
        }) = self.gesture.as_mut()
        else {
            return;
        };
        let (layer, origin) = (*layer, *offset);
        let to = [p.x - origin[0] as f32, p.y - origin[1] as f32];
        let radius = (sub.tip.size / 2.0).max(1.0);
        let step = (radius * 0.2).max(1.0);
        let (dx, dy) = (to[0] - last[0], to[1] - last[1]);
        let length = dx.hypot(dy);
        if length < 0.5 {
            return;
        }
        let mut dirty: Option<[u32; 4]> = None;
        if let Some(raster) = doc::raster_mut(&mut cx.world.arena, layer) {
            let (width, height) = (raster.width(), raster.height());
            let mut along = step - *since;
            let unit = [dx / length, dy / length];
            // Liquify keeps its middle whole as far out as its Hardness
            // says (crash course CC-4).
            let hardness = if crate::blend::is_liquify(sub.mode) {
                sub.tip.hardness
            } else {
                0.0
            };
            let dabs = Dabs {
                size: [width, height],
                kind,
                stamp: (sub.mode == crate::blend::COPY_STAMP).then_some(stamp),
                radius,
                strength: sub.tip.opacity,
                motion: [unit[0] * step, unit[1] * step],
                hardness,
            };
            while along <= length {
                let at = [last[0] + unit[0] * along, last[1] + unit[1] * along];
                let changed = match (work.as_mut(), source.as_ref()) {
                    (Some(Samples::Bytes(work)), Some(Samples::Bytes(from))) => {
                        dabs.lay(work, from, at)
                    }
                    (Some(Samples::Deep(work)), Some(Samples::Deep(from))) => {
                        dabs.lay(work, from, at)
                    }
                    (Some(work), _) => {
                        at_depth!(work.pixels(), work => dabs.lay(work, &[], at))
                    }
                    (None, _) => raster
                        .bytes_mut()
                        .zip(before.bytes())
                        .and_then(|(pixels, from)| dabs.lay(pixels, from, at)),
                };
                if let Some([x0, y0, x1, y1]) = changed {
                    dirty = Some(dirty.map_or([x0, y0, x1, y1], |[a, b, c, d]| {
                        [a.min(x0), b.min(y0), c.max(x1), d.max(y1)]
                    }));
                }
                along += step;
            }
            *since = length - (along - step);
            // The layer takes back what the dabs left.
            if let (Some(work), Some(rect)) = (work.as_mut(), dirty) {
                at_depth!(work.pixels(), work => put_back(raster, work, rect));
            }
        }
        *last = to;
        if let (Some([x0, y0, x1, y1]), Some(doc)) = (dirty, self.docs.get_mut(self.active)) {
            let shift = |value: u32, by: i64| (i64::from(value) + by).max(0) as u32;
            let rect = [
                shift(x0, origin[0]),
                shift(y0, origin[1]),
                shift(x1, origin[0]),
                shift(y1, origin[1]),
            ];
            doc.compositor.refresh(&cx.world.arena, rect);
        }
    }

    /// The Blend tool lifted: the whole drag is one undo step.
    pub(super) fn blend_release(&mut self, gesture: Gesture, cx: &mut AppletContext<'_>) {
        let Gesture::Blend {
            layer,
            before,
            label,
            ..
        } = gesture
        else {
            return;
        };
        let Some(raster) = doc::raster(&cx.world.arena, layer) else {
            return;
        };
        let patch = crate::depth::patch(&before, raster);
        if let Some(patch) = patch {
            cx.record(ArenaEdit(sue_core::txn::RasterEdit::new(
                layer,
                label,
                vec![patch],
            )));
        }
    }
}

/// How a drag of the Blend tool dabs.
struct Dabs {
    size: [u32; 2],
    kind: crate::blend::BlendKind,
    /// The Copy stamp: how far off it copies from, once that is known.
    stamp: Option<Option<[f32; 2]>>,
    radius: f32,
    strength: f32,
    motion: [f32; 2],
    hardness: f32,
}

impl Dabs {
    /// One dab at `at`. The Copy stamp reads `from`.
    fn lay<S: Depth>(&self, pixels: &mut [S], from: &[S], at: [f32; 2]) -> Option<[u32; 4]> {
        let [width, height] = self.size;
        let (radius, strength) = (self.radius, self.strength);
        match self.stamp {
            Some(gap) => {
                crate::blend::stamp(pixels, width, height, from, at, radius, strength, gap?)
            }
            None => crate::blend::dab_hard(
                pixels,
                width,
                height,
                self.kind,
                at,
                radius,
                strength,
                self.motion,
                self.hardness,
            ),
        }
    }
}

/// The RGBA samples to blend apart from the raster: a gray mask's, its
/// value in every channel, or a layer's of 16 bits. `None` for a layer
/// that blends in its own bytes.
fn working(raster: &RasterTile2D) -> Option<Samples> {
    fn gray<S: Depth>(values: &[S]) -> Vec<S> {
        values.iter().flat_map(|&v| [v, v, v, S::FULL]).collect()
    }
    let samples = Samples::of(raster)?;
    match (raster.format(), samples) {
        (PixelFormat::Gray8, Samples::Bytes(values)) => Some(Samples::Bytes(gray(&values))),
        (PixelFormat::Gray8, Samples::Deep(values)) => Some(Samples::Deep(gray(&values))),
        (_, samples @ Samples::Deep(_)) => Some(samples),
        _ => None,
    }
}

/// Puts `[x0, y0, x1, y1]` of the samples blended apart into the raster.
fn put_back<S: Depth>(raster: &mut RasterTile2D, work: &[S], [x0, y0, x1, y1]: [u32; 4]) {
    let (width, height) = (raster.width() as usize, raster.height());
    let (x1, y1) = (x1.min(width as u32), y1.min(height));
    if x0 >= x1 || y0 >= y1 {
        return;
    }
    let per = 4 / raster.format().channels();
    let mut samples = Vec::with_capacity(((x1 - x0) * (y1 - y0)) as usize * 4 / per);
    for y in y0 as usize..y1 as usize {
        let row = &work[(y * width + x0 as usize) * 4..(y * width + x1 as usize) * 4];
        samples.extend(
            row.iter()
                .step_by(per)
                .map(|sample| (sample.raw() * (65_535 / S::FULL.raw())) as u16),
        );
    }
    raster.write16([x0, y0, x1 - x0, y1 - y0], &samples);
}
