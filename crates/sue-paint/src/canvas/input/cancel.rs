//! A second finger takes over for navigation. An interrupted drag must
//! leave the document as it was before the first finger went down. In
//! particular, a preview is not a finished edit to put on the undo stack.

use crate::doc;
use crate::studio::{Gesture, SuePaint};
use sue_core::{Arena, EntityId, PixelFormat, ReversibleTransaction, Value};
use sue_model::picture;
use sue_wm::AppletContext;

impl SuePaint {
    pub(crate) fn abandon_touch(&mut self, cx: &mut AppletContext<'_>) {
        if matches!(self.gesture, Some(Gesture::Engine(_))) {
            // The pen may be ahead of the worker. Cancel just the
            // unlifted contact and leave any earlier lifts to finish.
            self.engine_abandon(cx);
            self.cancel_drag_3d(cx);
            return;
        }
        self.cancel_drag_3d(cx);
        // Take the gesture once. No later release should commit it, and
        // any transform left open should render its resting preview.
        let Some(gesture) = self.gesture.take() else {
            return;
        };
        let arena = &mut cx.world.arena;
        match gesture {
            Gesture::Move { layers, .. } => {
                for (layer, _, before) in layers {
                    Self::restore_pair(arena, layer, [picture::X, picture::Y], &before);
                }
            }
            Gesture::Nudge {
                entity,
                keys,
                before,
                ..
            } => {
                Self::restore_pair(arena, entity, keys, &before);
            }
            Gesture::RulerHandle {
                picture,
                handle,
                before,
            } => {
                Self::restore_property(arena, picture, handle.key(), before);
                return;
            }
            Gesture::LightTable {
                preview, centre, ..
            } => {
                self.light_centre = centre;
                if let Some(mut edit) = preview
                    && let Err(error) = edit.revert(arena)
                {
                    cx.fail(crate::why(&error));
                }
            }
            Gesture::Keyed {
                preview: Some(mut edit),
                ..
            } => {
                if let Err(error) = edit.revert(arena) {
                    cx.fail(crate::why(&error));
                }
            }
            Gesture::Blend { layer, before, .. }
            | Gesture::MoveLines { layer, before, .. }
            | Gesture::VectorErase {
                layer,
                before,
                changed: true,
                ..
            }
            | Gesture::Correct {
                layer,
                before,
                changed: true,
                ..
            } => {
                Self::restore_preview_pixels(arena, layer, &before);
            }
            Gesture::Lines(lines) => Self::lines_abandon(*lines, arena),
            Gesture::SelectPaint { before, .. } => {
                if let Some(doc) = self.doc_mut() {
                    // Cancel must not replace Reselect's own saved mask.
                    doc.selection = before;
                    doc.edges = None;
                }
                return;
            }
            Gesture::Camera { .. } => {
                self.camera_pending = None;
                return;
            }
            Gesture::Pick { before, clear, .. } => {
                self.set_drawing_color(before);
                self.transparent = clear;
                return;
            }
            Gesture::CanvasSize { from, .. } => {
                if let Some(crate::dialogs::Dialog::Canvas(canvas)) = &mut self.dialog {
                    *canvas = from;
                }
                return;
            }
            Gesture::Pin { before, .. } => {
                if let Some(warp) = &mut self.warp {
                    warp.pins = before;
                    self.warp_preview(cx);
                }
                return;
            }
            Gesture::Transform { .. } if self.move_lift => {
                // Move Layer starts a private transform for selected
                // pixels. It has no Apply/Cancel session to return to.
                self.finish_transform(cx, false);
                self.move_lift = false;
                return;
            }
            Gesture::Transform {
                free,
                pivot,
                pivot_at,
                quad,
                center,
                scale,
                angle,
                points,
                ..
            } => {
                if let Some(session) = &mut self.transform {
                    session.free = free;
                    session.pivot = pivot;
                    session.pivot_at = pivot_at;
                    session.corners = quad;
                    session.center = center;
                    session.scale = scale;
                    session.angle = angle;
                    if let Some(mesh) = &mut session.mesh {
                        mesh.to = points;
                    }
                    self.transform_preview(cx);
                }
                return;
            }
            // Traced shapes, fills and other uncommitted gestures have
            // no pixels or properties to restore.
            _ => return,
        }
        if let Some(doc) = self.doc_mut() {
            doc.compositor
                .refresh(&cx.world.arena, [0, 0, u32::MAX, u32::MAX]);
        }
    }

    pub(in crate::canvas) fn restore_property(
        arena: &mut Arena,
        entity: EntityId,
        key: &'static str,
        before: Option<Value>,
    ) {
        if let Ok(entity) = arena.get_by_id_mut(entity) {
            if let Some(value) = before {
                entity.properties_mut().set(key, value);
            } else {
                entity.properties_mut().remove(key);
            }
        }
    }

    /// Only pixels change before the vector edit is committed. Mask
    /// blending temporarily expands every gray sample into an RGBA dab.
    pub(in crate::canvas) fn restore_preview_pixels(
        arena: &mut Arena,
        layer: EntityId,
        before: &[u8],
    ) {
        if before.is_empty() {
            return;
        }
        let Some(raster) = doc::raster_mut(arena, layer) else {
            return;
        };
        let gray = raster.format() == PixelFormat::Gray8;
        if let Some(bytes) = raster.bytes_mut() {
            if bytes.len() == before.len() {
                bytes.copy_from_slice(before);
            } else if gray && bytes.len().checked_mul(4) == Some(before.len()) {
                for (value, rgba) in bytes.iter_mut().zip(before.as_chunks::<4>().0) {
                    *value = rgba[0];
                }
            }
        }
    }
}

#[cfg(test)]
mod tests;
