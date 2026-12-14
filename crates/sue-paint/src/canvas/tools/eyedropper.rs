//! The Eyedropper tool on the canvas: a press picks the color under the
//! pointer, and a drag keeps picking. The color from before the press is
//! kept with the gesture: the loupe shows it under the new one, and Esc
//! puts it back (`canvas/input.rs`).

use sue_wm::AppletContext;

use super::Press;
use crate::studio::{Gesture, SuePaint};
use crate::tools::SubTool;

impl SuePaint {
    /// The Eyedropper pressed: picks as its sub tool says, and keeps
    /// picking while it drags.
    pub(super) fn eyedropper_press(
        &mut self,
        press: &Press,
        sub: &SubTool,
        cx: &mut AppletContext<'_>,
    ) {
        let Press {
            pos,
            viewport,
            size,
            ..
        } = *press;
        // The color from before, for the loupe's lower half and for Esc.
        let (before, clear) = (self.drawing_color(), self.transparent);
        self.pick(pos, sub.mode, viewport, size, cx);
        self.gesture = Some(Gesture::Pick {
            mode: sub.mode,
            before,
            clear,
        });
    }
}
