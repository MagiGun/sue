//! The tools on an endless canvas ([`crate::canvas::endless`]). There is
//! no pixel to fill, blend or select there: the pens, the figures, Lasso
//! fill, the Eraser, Object, the Eyedropper and the view's own tools work,
//! and every other tool says that it does not.

use egui::{Pos2, Rect};
use sue_wm::AppletContext;

use super::Press;
use crate::canvas::endless::pen::draws;
use crate::studio::{Gesture, SuePaint};
use crate::tools::{SATURATED_LINES, SPEED_LINES, SubTool, Tool};
use crate::vector::Erase;

/// Whether `sub` does something on an endless canvas.
pub(crate) fn works(sub: &SubTool) -> bool {
    // An endless canvas has no pixels to draw on.
    if sub.brush_rows.pixel.is_some() || crate::pixel_art::figure::whole(sub) {
        return false;
    }
    match sub.tool {
        Tool::Hand | Tool::Zoom | Tool::Eyedropper => true,
        Tool::Figure => !matches!(sub.mode, SATURATED_LINES | SPEED_LINES),
        // Remove dust and the two after it are for pixels.
        Tool::CorrectLine => sub.mode <= 6,
        // Object: picks lines and moves them.
        Tool::Operation => sub.mode == 0,
        tool => draws(tool),
    }
}

impl SuePaint {
    /// A press on an endless canvas handed to `sub`.
    pub(super) fn endless_press(
        &mut self,
        sub: SubTool,
        press: &Press,
        cx: &mut AppletContext<'_>,
    ) {
        if !works(&sub) {
            cx.notify(tr!("endless-tool", tool = crate::localize(&sub.name)));
            return;
        }
        let Press { pos, viewport, .. } = *press;
        let raster = self.endless_raster(&cx.world.arena);
        if raster && matches!(sub.tool, Tool::Operation | Tool::CorrectLine) {
            cx.notify(tr!(
                "endless-raster-no-lines",
                tool = crate::localize(&sub.name)
            ));
            return;
        }
        // What lifted may be at work still. Whoever draws waits for it
        // where it is at work on lines, and not for pixels.
        let waits = match sub.tool {
            Tool::Hand | Tool::Zoom | Tool::Eyedropper | Tool::CorrectLine => false,
            Tool::Eraser if !raster && Erase::of(sub.kind) == Erase::Intersection => false,
            Tool::Operation => true,
            _ => self.is_at_lines(),
        };
        if waits {
            self.finish_sweeping(cx);
        }
        match sub.tool {
            Tool::Hand => self.hand_press(press, &sub),
            Tool::Zoom => self.zoom_press(press, &sub),
            Tool::Eyedropper => self.eyedropper_press(press, &sub, cx),
            Tool::Operation => self.endless_object_press(pos, press.modifiers, viewport, cx),
            Tool::CorrectLine => self.endless_sweep_press(pos, &sub, viewport, cx),
            Tool::Figure => {
                // The rows that need a raster layer are asked for there.
                if self.endless_target(cx).is_some() {
                    self.figure_press(press, sub, cx);
                }
            }
            // Pixels are erased where it touches them.
            Tool::Eraser if !raster && Erase::of(sub.kind) != Erase::Touched => {
                self.endless_sweep_press(pos, &sub, viewport, cx);
            }
            _ => self.endless_pen_press(pos, press.modifiers.shift, &sub, viewport, cx),
        }
    }

    /// A gesture of an endless canvas goes on to `pos`.
    pub(super) fn endless_gesture_drag(
        &mut self,
        pos: Pos2,
        viewport: Rect,
        cx: &mut AppletContext<'_>,
    ) {
        match self.gesture {
            Some(Gesture::Endless(_)) => self.endless_drag(pos),
            Some(Gesture::EndlessSweep(_)) => self.endless_sweep_drag(pos, viewport, cx),
            Some(Gesture::EndlessHold(_)) => self.endless_hold_drag(pos, viewport),
            _ => {}
        }
    }
}
