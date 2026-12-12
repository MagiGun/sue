//! Picking under the pointer: the color, the layer and the drawing
//! figure's body part, and the current layer's pixels placed on the
//! picture for the fills that look at it.

use egui::{Pos2, Rect};
use sue_core::EntityId;
use sue_wm::AppletContext;

use super::overlays::segment_distance;
use crate::doc;
use crate::fill::{Exclude, Refer};
use crate::select::Op;
use crate::studio::SuePaint;
use crate::tools::Tool;

/// An Exclude row with every toggle off: the Eyedropper then reads what
/// is shown as it is.
const NOTHING_LEFT_OUT: Exclude = Exclude {
    drafts: false,
    text: false,
    paper: false,
    locked: false,
    editing: false,
};

impl SuePaint {
    /// The topmost shown layer with paint under picture point `p`, less
    /// what `exclude` leaves out (Select layer's Exclude row).
    pub(crate) fn layer_painted_at(
        &self,
        arena: &sue_core::Arena,
        p: Pos2,
        exclude: Exclude,
    ) -> Option<EntityId> {
        let p = [p.x.floor() as i64, p.y.floor() as i64];
        self.layers_painted_in(arena, [p, p], exclude)
            .first()
            .copied()
    }

    /// Every layer that shows paint in the picture box between the two
    /// pixels of `area` (both in it), topmost first, less what `exclude`
    /// leaves out. What counts is what the compositor lays there in the
    /// frame shown: a layer in a hidden folder, at no opacity, masked
    /// away or clipped to nothing there shows none.
    pub(crate) fn layers_painted_in(
        &self,
        arena: &sue_core::Arena,
        area: [[i64; 2]; 2],
        exclude: Exclude,
    ) -> Vec<EntityId> {
        let Some(doc) = self.docs.get(self.active) else {
            return Vec::new();
        };
        let Some([width, height]) = arena
            .get_by_id(doc.picture)
            .ok()
            .and_then(sue_model::picture::size)
        else {
            return Vec::new();
        };
        let clamp = |value: i64, most: u32| value.clamp(0, i64::from(most)) as u32;
        let (left, right) = (area[0][0].min(area[1][0]), area[0][0].max(area[1][0]));
        let (top, bottom) = (area[0][1].min(area[1][1]), area[0][1].max(area[1][1]));
        let rect = [
            clamp(left, width),
            clamp(top, height),
            clamp(right + 1, width),
            clamp(bottom + 1, height),
        ];
        let mut view = self.frame_view(arena);
        // Onion skins are seen, not picked.
        if let Some(view) = view.as_mut() {
            view.onion.clear();
        }
        let shown = crate::composite::painted_in(
            arena,
            doc.picture,
            rect,
            crate::composite::RenderOptions {
                paper: !exclude.paper,
                drafts: !exclude.drafts,
            },
            view.as_ref(),
        );
        doc::layers(arena, doc.picture)
            .into_iter()
            .rev()
            .filter(|info| {
                shown.contains(&info.id)
                    && !(exclude.locked && info.locked)
                    && !(exclude.text
                        && arena
                            .get_by_id(info.id)
                            .is_ok_and(|entity| entity.class() == doc::TEXT))
            })
            .map(|info| info.id)
            .collect()
    }

    /// Makes the topmost shown layer with paint under picture point `p`
    /// the current layer (Ctrl, Shift and click; Select layer), less what
    /// `exclude` leaves out.
    pub(super) fn pick_layer_at(&mut self, arena: &sue_core::Arena, p: Pos2, exclude: Exclude) {
        let hits: Vec<EntityId> = self
            .layer_painted_at(arena, p, exclude)
            .into_iter()
            .collect();
        self.pick_layers(arena, &hits, Op::Replace);
    }

    /// Picks the layers `hits` (topmost first) as a selection tool
    /// combines a new area with the one there: `Replace` makes them the
    /// picked layers, the topmost the current one (nothing hit changes
    /// nothing); `Add` adds them to the picked ones; `Subtract` takes them
    /// away; `Intersect` keeps only the picked ones among them. The
    /// current layer stays current while it is still picked, else the
    /// topmost picked one takes over; when nothing would be left picked,
    /// the current layer stays, alone.
    pub(in crate::canvas) fn pick_layers(
        &mut self,
        arena: &sue_core::Arena,
        hits: &[EntityId],
        op: Op,
    ) {
        let Some(doc) = self.docs.get_mut(self.active) else {
            return;
        };
        let before: Vec<EntityId> = doc.layer.into_iter().chain(doc.picked.clone()).collect();
        let picked: Vec<EntityId> = match op {
            Op::Replace => hits.to_vec(),
            Op::Add => {
                let mut all = before.clone();
                all.extend(hits.iter().filter(|hit| !before.contains(hit)));
                all
            }
            Op::Subtract => before
                .iter()
                .copied()
                .filter(|layer| !hits.contains(layer))
                .collect(),
            Op::Intersect => before
                .iter()
                .copied()
                .filter(|layer| hits.contains(layer))
                .collect(),
        };
        if picked.is_empty() {
            // A plain click on nothing changes nothing; with everything
            // taken away the current layer stays, alone.
            if op != Op::Replace {
                doc.picked.clear();
            }
            return;
        }
        let current = match (op, doc.layer) {
            (Op::Replace, _) | (_, None) => picked[0],
            (_, Some(layer)) if picked.contains(&layer) => layer,
            // The current layer was taken away: the topmost picked one.
            _ => doc::layers(arena, doc.picture)
                .into_iter()
                .rev()
                .map(|info| info.id)
                .find(|layer| picked.contains(layer))
                .unwrap_or(picked[0]),
        };
        if doc.layer != Some(current) {
            doc.mask_edit = false;
        }
        doc.layer = Some(current);
        doc.picked = picked
            .into_iter()
            .filter(|layer| *layer != current)
            .collect();
    }

    /// Picks the color under `pos`: as shown (`mode` 0, less what the
    /// Eyedropper's Exclude row leaves out), or from the
    /// layers (1) the Eyedropper's Reference names, the editing one unless
    /// it says more, less what its Exclude row leaves out. Picking from
    /// layers where none has paint picks the transparent color.
    pub(super) fn pick(
        &mut self,
        pos: Pos2,
        mode: u8,
        viewport: Rect,
        size: [u32; 2],
        cx: &AppletContext<'_>,
    ) {
        let Some(doc) = self.docs.get(self.active) else {
            return;
        };
        let p = doc.view.to_picture(viewport, size, pos);
        if p.x < 0.0 || p.y < 0.0 || p.x >= size[0] as f32 || p.y >= size[1] as f32 {
            return;
        }
        let (x, y) = (p.x as u32, p.y as u32);
        let leaves_out = {
            let sub = self.toolbox.of(Tool::Eyedropper);
            (sub.exclude != NOTHING_LEFT_OUT).then_some(sub.exclude)
        };
        let rgba = if mode == 0 {
            match leaves_out {
                // What is shown, less the layers its Exclude row leaves
                // out; nothing shown there picks nothing.
                Some(exclude) => {
                    let arena = &cx.world.arena;
                    let layers = crate::fill::ReferLayer::of_picture(arena, doc.picture);
                    let keep =
                        crate::fill::referred(&layers, doc.layer, &doc.picked, Refer::All, exclude);
                    let mut view = self.frame_view(arena).unwrap_or_default();
                    // Onion skins are seen, not picked.
                    view.onion.clear();
                    view.hidden.extend(
                        layers
                            .iter()
                            .filter(|layer| !layer.folder && !keep.contains(&layer.id))
                            .map(|layer| layer.id),
                    );
                    let pixel = crate::composite::render_view(
                        arena,
                        doc.picture,
                        [x, y, x + 1, y + 1],
                        crate::composite::RenderOptions {
                            paper: !exclude.paper,
                            drafts: !exclude.drafts,
                        },
                        Some(&view),
                    );
                    pixel
                        .get(..4)
                        .map(|pixel| [pixel[0], pixel[1], pixel[2], pixel[3]])
                        .filter(|pixel| pixel[3] > 0)
                }
                None => doc.screen_pixel(&cx.world.arena, x, y),
            }
        } else {
            let sub = self.toolbox.of(Tool::Eyedropper);
            let arena = &cx.world.arena;
            match sub.referred() {
                Refer::Editing => self.layer_info(arena).map(|info| {
                    doc::raster(arena, info.id)
                        .and_then(|raster| {
                            let (lx, ly) = (
                                i64::from(x) - info.style.offset[0],
                                i64::from(y) - info.style.offset[1],
                            );
                            if lx < 0
                                || ly < 0
                                || lx >= i64::from(raster.width())
                                || ly >= i64::from(raster.height())
                            {
                                return None;
                            }
                            let at = ((ly as u32 * raster.width() + lx as u32) * 4) as usize;
                            let pixel = raster.bytes()?.get(at..at + 4)?;
                            Some([pixel[0], pixel[1], pixel[2], pixel[3]])
                        })
                        .unwrap_or([0; 4])
                }),
                refer => {
                    let layers = crate::fill::ReferLayer::of_picture(arena, doc.picture);
                    let keep =
                        crate::fill::referred(&layers, doc.layer, &doc.picked, refer, sub.exclude);
                    let view = crate::composite::FrameView {
                        hidden: layers
                            .iter()
                            .filter(|layer| !layer.folder && !keep.contains(&layer.id))
                            .map(|layer| layer.id)
                            .collect(),
                        ..crate::composite::FrameView::default()
                    };
                    let pixel = crate::composite::render_view(
                        arena,
                        doc.picture,
                        [x, y, x + 1, y + 1],
                        crate::composite::RenderOptions {
                            paper: !sub.exclude.paper,
                            drafts: !sub.exclude.drafts,
                        },
                        Some(&view),
                    );
                    pixel
                        .get(..4)
                        .map(|pixel| [pixel[0], pixel[1], pixel[2], pixel[3]])
                }
            }
        };
        match rgba {
            // Nothing painted there on the layers looked at: the
            // transparent color (Obtain layer color on an empty spot).
            Some([_, _, _, 0]) if mode != 0 => self.transparent = true,
            Some([r, g, b, _]) => {
                self.transparent = false;
                self.set_drawing_color([r, g, b]);
            }
            None => {}
        }
    }

    /// The current layer's pixels where they sit on a picture of `size`
    /// (straight RGBA8), for fills that look at it.
    pub(crate) fn layer_on_picture(
        &self,
        arena: &sue_core::Arena,
        size: [u32; 2],
    ) -> Option<Vec<u8>> {
        let info = self.layer_info(arena)?;
        let raster = doc::raster(arena, info.id)?;
        let bytes = raster.bytes()?;
        if info.style.offset == [0, 0] && [raster.width(), raster.height()] == size {
            return Some(bytes.to_vec());
        }
        let mut placed = vec![0_u8; (size[0] * size[1] * 4) as usize];
        for y in 0..raster.height() {
            for x in 0..raster.width() {
                let (px, py) = (
                    i64::from(x) + info.style.offset[0],
                    i64::from(y) + info.style.offset[1],
                );
                if px < 0 || py < 0 || px >= i64::from(size[0]) || py >= i64::from(size[1]) {
                    continue;
                }
                let from = ((y * raster.width() + x) * 4) as usize;
                let to = ((py as u32 * size[0] + px as u32) * 4) as usize;
                placed[to..to + 4].copy_from_slice(&bytes[from..from + 4]);
            }
        }
        Some(placed)
    }

    /// The drawing figure's body part (its joint) under picture point `p`
    /// on 3D layer `layer`, if there is one near enough.
    pub(crate) fn figure_part_at(
        &self,
        arena: &sue_core::Arena,
        layer: sue_core::EntityId,
        p: Pos2,
        size: [u32; 2],
    ) -> Option<usize> {
        let model = arena
            .get_by_id(crate::figure::of_layer(arena, layer)?)
            .ok()?;
        let (pose, body) = (
            crate::figure::Pose::of(model),
            crate::figure::Body::of(model),
        );
        let view = crate::three::View3D::of(arena.get_by_id(layer).ok()?);
        let raster = doc::raster(arena, layer)?;
        let lens =
            crate::three::Camera::new(&view, [raster.width(), raster.height()], body.frame());
        let offset = self
            .layer_info(arena)
            .map_or([0, 0], |info| info.style.offset);
        let local = [p.x - offset[0] as f32, p.y - offset[1] as f32];
        let zoom = self.doc().map_or(1.0, |doc| doc.view.zoom).max(0.01);
        let reach = (16.0 / zoom).max(size[0].min(size[1]) as f32 * 0.004);
        crate::figure::bones(&pose, &body)
            .iter()
            .enumerate()
            .filter_map(|(joint, (start, end))| {
                let (a, b) = (lens.project(*start)?, lens.project(*end)?);
                let distance = segment_distance(local, a, b);
                (distance <= reach).then_some((joint, distance))
            })
            .min_by(|x, y| x.1.total_cmp(&y.1))
            .map(|(joint, _)| joint)
    }
}
