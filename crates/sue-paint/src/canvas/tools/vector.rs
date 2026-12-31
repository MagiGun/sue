//! Vector layers on the canvas: the eraser that takes vector lines away,
//! as its Vector setting says, and paints the layer again from the lines
//! left.

use egui::{Pos2, Rect};
use sue_core::EntityId;
use sue_wm::AppletContext;

use super::Press;
use crate::studio::{Gesture, SuePaint};
use crate::tools::SubTool;

impl SuePaint {
    /// The eraser pressed on the vector layer `layer` (at `offset` in the
    /// picture) with a tip `tip_size` across.
    pub(super) fn vector_erase_press(
        &mut self,
        layer: EntityId,
        offset: [i64; 2],
        tip_size: f32,
        sub: &SubTool,
        press: &Press,
        cx: &mut AppletContext<'_>,
    ) {
        let Press {
            pos,
            p,
            viewport,
            size,
            ..
        } = *press;
        let Some(mend) = crate::vector::Mend::begin(&cx.world.arena, layer) else {
            return;
        };
        if !crate::vector::replayable(mend.start()) {
            cx.fail(tr!("lines-cannot-replay"));
            return;
        }
        self.gesture = Some(Gesture::VectorErase {
            mend: Box::new(mend),
            last: [p.x - offset[0] as f32, p.y - offset[1] as f32],
            radius: (tip_size / 2.0).max(0.5),
            mode: crate::vector::Erase::of(sub.kind),
            offset,
            label: crate::localize(&sub.name),
        });
        self.vector_erase_drag(pos, viewport, size, cx);
    }

    /// The eraser on a vector layer dragged to `pos`: every line it passes
    /// over goes as its Vector setting says, and the layer is painted again
    /// from the lines left.
    pub(super) fn vector_erase_drag(
        &mut self,
        pos: Pos2,
        viewport: Rect,
        size: [u32; 2],
        cx: &mut AppletContext<'_>,
    ) {
        let Some(view) = self.docs.get(self.active).map(|doc| doc.view) else {
            return;
        };
        let p = view.to_picture(viewport, size, pos);
        let Some(Gesture::VectorErase {
            mend,
            last,
            radius,
            mode,
            offset,
            ..
        }) = self.gesture.as_mut()
        else {
            return;
        };
        let to = [p.x - offset[0] as f32, p.y - offset[1] as f32];
        let erased = Self::erased_between(mend.shown(), *last, to, [0.0; 2], *radius, *mode);
        *last = to;
        let Some(left) = erased else {
            return;
        };
        let changed = mend.show(&mut cx.world.arena, left);
        let layer = mend.layer();
        self.refresh_lines(&cx.world.arena, layer, &changed);
    }

    /// The eraser lifted from a vector layer: the lines left and their
    /// pixels as one undo step.
    pub(super) fn vector_erase_release(&mut self, gesture: Gesture, cx: &mut AppletContext<'_>) {
        let Gesture::VectorErase { mend, label, .. } = gesture else {
            return;
        };
        self.keep_mended(*mend, &label, cx);
    }
}
