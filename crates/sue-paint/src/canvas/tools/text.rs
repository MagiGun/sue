//! The Text tool on the canvas: a click types (or goes on typing), and
//! Text on Curve draws its curve first.

use egui::{Pos2, Rect};
use sue_wm::AppletContext;

use super::Press;
use crate::studio::{Gesture, SuePaint};
use crate::tools::SubTool;

impl SuePaint {
    /// The Text tool pressed.
    pub(super) fn text_press(&mut self, press: &Press, sub: SubTool, cx: &mut AppletContext<'_>) {
        let p = press.p;
        // Text on Curve: the curve is drawn first, then typed along.
        if sub.mode == 1 && !self.typing_holds(p) {
            self.finish_typing(cx);
            self.gesture = Some(Gesture::Outline {
                sub: Box::new(sub),
                points: vec![[p.x, p.y]],
            });
            return;
        }
        match self.typing.as_mut() {
            Some(typing) if press.modifiers.shift && typing.holds(p) => typing.pick(p, true),
            _ => self.text_at(p, cx),
        }
        if self.typing.is_some() {
            self.gesture = Some(Gesture::Letters);
        }
    }

    /// A drag over the words being typed picks their letters.
    pub(super) fn letters_drag(&mut self, pos: Pos2, viewport: Rect, size: [u32; 2]) {
        if let (Some(doc), Some(typing)) = (self.docs.get(self.active), self.typing.as_mut()) {
            typing.pick(doc.view.to_picture(viewport, size, pos), true);
        }
    }
}
