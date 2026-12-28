//! Geometry from the live input pass. A tiled thumbnail, a detached view
//! or a previous pass's response must never stand in for the active tab.
use super::View;
use crate::studio::{Doc, SuePaint};
use egui::{Context, Id, LayerId, Rect, Response, Vec2, emath::TSTransform, pos2};
use sue_core::{Arena, EntityId};
use sue_model::picture;

/// Input coordinates of the main canvas in one completed UI pass.
#[derive(Clone, Copy, Debug)]
pub struct CanvasInput {
    /// The zoom, orientation and pan used by the pointer.
    pub view: View,
    /// The canvas before clipping. The view is centered relative to this rectangle.
    pub viewport: Rect,
    /// The visible input rectangle in UI points. Floating controls can cover parts.
    pub clip: Rect,
    /// The playhead when the input surface was drawn.
    pub frame: u32,
    size: [u32; 2],
    picture: EntityId,
    tab: u64,
    revision: u64,
    layer: LayerId,
    pass: u64,
}

fn key(ctx: &Context) -> Id {
    ctx.viewport_id().0.with("sue-paint-canvas-input")
}

impl CanvasInput {
    pub(crate) fn capture(
        doc: &Doc,
        viewport: Rect,
        size: [u32; 2],
        response: &Response,
        revision: u64,
    ) -> Option<Self> {
        let clip = viewport.intersect(response.interact_rect);
        let view = doc.view;
        if !response.enabled()
            || !response.visible()
            || !viewport.is_positive()
            || !viewport.is_finite()
            || !clip.is_positive()
            || !clip.is_finite()
            || size.contains(&0)
            || !view.fitted
            || !view.zoom.is_finite()
            || view.zoom <= 0.
            || !view.pan.is_finite()
            || !view.rotation.is_finite()
        {
            return None;
        }
        Some(Self {
            view,
            viewport,
            clip,
            size,
            frame: doc.frame,
            picture: doc.picture,
            tab: doc.gpu_key,
            revision,
            layer: response.layer_id,
            pass: response.ctx.cumulative_pass_nr(),
        })
    }

    fn matches(&self, doc: &Doc) -> bool {
        doc.window.is_none()
            && doc.gpu_key == self.tab
            && doc.picture == self.picture
            && doc.view == self.view
            && doc.frame == self.frame
            && doc.playing.is_none()
            && !doc
                .compositor
                .view()
                .is_some_and(|v| v.world_edit.is_some() || v.world_place.is_some())
    }

    pub(crate) fn publish(self, ctx: &Context, paint: &SuePaint, arena: &Arena) {
        // A scrollbar can pan after painting, and a detached window can
        // temporarily borrow the main column to draw another document.
        if !paint.doc().is_some_and(|doc| self.matches(doc))
            || paint.viewport != self.viewport
            || paint.canvas_input_blocked(ctx)
            || paint.new_canvas.category.is_some()
            || paint.screen_pick.is_some()
            || paint.cel_peek.is_some()
            || paint.camera_guides(arena).is_some()
            || paint.camera_pending.is_some()
        {
            return;
        }
        let id = key(ctx);
        ctx.data_mut(|data| data.insert_temp(id, self));
    }

    /// Read without taking focus, drawing a frame or moving the playhead.
    /// An edit since the last pass requires a fresh frame before use.
    #[must_use]
    pub fn current(ctx: &Context, arena: &Arena, picture: EntityId) -> Option<Self> {
        let id = key(ctx);
        let input = ctx.data(|data| data.get_temp::<Self>(id))?;
        if input.pass.checked_add(1)? != ctx.cumulative_pass_nr()
            || input.picture != picture
            || input.revision != arena.revision()
            || picture::size(arena.get_by_id(picture).ok()?)? != input.size
            || ctx
                .layer_transform_to_global(input.layer)
                .is_some_and(|t| t != TSTransform::IDENTITY)
        {
            return None;
        }
        Some(input)
    }

    /// Picture to UI and UI to picture, each as two affine rows applied
    /// to `[x,y,1]`. Pixel centers are at `[column + 0.5, row + 0.5]`.
    #[must_use]
    pub fn transforms(&self) -> ([[f64; 3]; 2], [[f64; 3]; 2]) {
        let [x, y] = self.size.map(|n| n as f32 * 0.5);
        let center = self.view.to_screen(self.viewport, self.size, pos2(x, y));
        // Use the native axes before translation. Subtracting adjacent
        // screen points loses precision at low zoom or after a long pan.
        let unit = View {
            zoom: 1.,
            ..self.view
        };
        let [u, v] = [Vec2::X, Vec2::Y].map(|axis| unit.screen_delta(axis));
        let [a, b, c, d] = [u.x, v.x, u.y, v.y].map(|n| f64::from(n) * f64::from(self.view.zoom));
        let tx = f64::from(center.x) - a * f64::from(x) - b * f64::from(y);
        let ty = f64::from(center.y) - c * f64::from(x) - d * f64::from(y);
        let det = a * d - b * c;
        (
            [[a, b, tx], [c, d, ty]],
            [
                [d / det, -b / det, (b * ty - d * tx) / det],
                [-c / det, a / det, (c * tx - a * ty) / det],
            ],
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::{Pos2, RawInput, Sense, vec2};

    fn at(matrix: [[f64; 3]; 2], p: Pos2) -> Pos2 {
        let [x, y] = matrix.map(|[a, b, c]| (a * f64::from(p.x) + b * f64::from(p.y) + c) as f32);
        pos2(x, y)
    }

    fn capture(doc: &Doc) -> Option<CanvasInput> {
        let ctx = Context::default();
        let mut input = None;
        let viewport = Rect::from_min_max(pos2(10., 30.), pos2(910., 730.));
        let raw = RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1024., 768.))),
            ..Default::default()
        };
        ctx.run_ui(raw, |ui| {
            ui.set_clip_rect(Rect::from_min_max(pos2(62., 21.), pos2(780., 684.)));
            let response = ui.interact(viewport, Id::unique("input"), Sense::click_and_drag());
            input = CanvasInput::capture(doc, viewport, [1573, 921], &response, 0);
        })
        .drop_without_applying_deltas();
        input
    }

    #[test]
    fn both_maps_follow_pointer_geometry_around_the_unclipped_center() {
        let mut doc = Doc::new(EntityId::new());
        for (zoom, rotation, flip_h, flip_v) in [
            (0.01, 37., true, false),
            (1.75, -111., false, true),
            (64., 90., true, true),
            (3., 0., false, false),
        ] {
            doc.view = View {
                zoom,
                rotation,
                flip_h,
                flip_v,
                pan: vec2(-63.25, 22.75),
                fitted: true,
            };
            let input = capture(&doc).unwrap();
            assert_eq!(
                input.clip,
                Rect::from_min_max(pos2(62., 30.), pos2(780., 684.))
            );
            let (to_ui, to_picture) = input.transforms();
            for p in [pos2(0.5, 0.5), pos2(786.5, 460.5), pos2(1572.5, 920.5)] {
                let shown = doc.view.to_screen(input.viewport, input.size, p);
                assert!(at(to_ui, p).distance(shown) < 0.01);
                let native = doc.view.to_picture(input.viewport, input.size, shown);
                assert!(at(to_picture, shown).distance(native) < 0.01);
                assert!(at(to_picture, at(to_ui, p)).distance(p) < 0.01);
            }
        }
    }

    #[test]
    fn reject_unfitted_or_invalid_views_and_another_tab_of_the_same_picture() {
        let mut doc = Doc::new(EntityId::new());
        assert!(capture(&doc).is_none());
        doc.view.fitted = true;
        let input = capture(&doc).unwrap();
        assert!(input.matches(&doc));
        let mut other = Doc::new(doc.picture);
        other.view = doc.view;
        assert!(!input.matches(&other));
        doc.window = Some(1);
        assert!(!input.matches(&doc));
        doc.window = None;
        doc.view.pan.x += 1.;
        assert!(!input.matches(&doc));
        for zoom in [0., -1., f32::INFINITY, f32::NAN] {
            doc.view.zoom = zoom;
            assert!(capture(&doc).is_none());
        }
    }
}
