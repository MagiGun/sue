//! The Frame Border tool on the canvas: a panel dragged as a rectangle
//! or a division, a polyline frame clicked corner by corner, or a frame
//! drawn round with the frame pen.

use egui::Pos2;
use sue_wm::AppletContext;

use super::Press;
use super::corners::clicks_corners;
use crate::select::Aspect;
use crate::studio::{Doc, Gesture, SuePaint};
use crate::tools::{SubTool, Tool};

/// Rectangle corners snap within twelve screen points of the page border.
pub(super) fn snap(arena: &sue_core::Arena, doc: &Doc, p: Pos2) -> Pos2 {
    let Some(borders) = crate::story::borders(arena, doc.picture) else {
        return p;
    };
    let reach = 12.0 / doc.view.zoom.max(0.01);
    crate::comic::snap_to_border(p.into(), borders.inner, reach).into()
}

/// The preview and the finished frame use the same constrained endpoint.
pub(super) fn end(sub: &SubTool, from: Pos2, p: Pos2, shift: bool) -> Pos2 {
    if sub.mode == 0 {
        let aspect = if shift { Aspect::Square } else { sub.aspect };
        return aspect.constrain(from.into(), p.into()).into();
    }
    if shift {
        return crate::canvas::shape::line_constrained(from.into(), p.into(), 0.0, true).into();
    }
    let delta = p - from;
    if delta.y.abs() < delta.x.abs() * 0.14 {
        Pos2::new(p.x, from.y)
    } else if delta.x.abs() < delta.y.abs() * 0.14 {
        Pos2::new(from.x, p.y)
    } else {
        p
    }
}

impl SuePaint {
    /// The Frame Border tool pressed.
    pub(super) fn frame_press(&mut self, press: &Press, sub: SubTool, cx: &mut AppletContext<'_>) {
        let Press { p, op, .. } = *press;
        let tool = Tool::Frame;
        if sub.mode == 1 && sub.division_shape != 0 {
            self.chrome.frame_cut = self.frame_cut_owner();
            self.corners_press(tool, &sub, press, cx);
        } else if sub.mode == crate::tools::FRAME_PEN {
            self.gesture = Some(Gesture::Outline {
                sub: Box::new(sub),
                points: vec![[p.x, p.y]],
            });
        } else if clicks_corners(tool, sub.mode) {
            self.corners_press(tool, &sub, press, cx);
        } else {
            let p = if sub.mode == 0
                && let Some(doc) = self.doc()
            {
                snap(&cx.world.arena, doc, p)
            } else {
                p
            };
            self.gesture = Some(Gesture::Shape {
                tool,
                sub: Box::new(sub),
                op,
                from: p,
                to: p,
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shift_constrains_frame_cuts_and_rectangle_aspect_is_honored() {
        let mut sub = SubTool::new(Tool::Frame, "", 1, crate::brush::Tip::default());
        let from = Pos2::new(10.0, 20.0);
        let drag = |x, y| from + egui::vec2(x, y);
        assert_eq!(end(&sub, from, drag(120.0, 75.0), false), drag(120.0, 75.0));
        for (dx, dy) in [(120.0, 75.0), (-120.0, 75.0), (120.0, -75.0)] {
            let cut = end(&sub, from, drag(dx, dy), true) - from;
            assert!((cut.x.abs() - cut.y.abs()).abs() < 0.001);
            assert!(cut.x * dx > 0.0 && cut.y * dy > 0.0);
        }
        assert!((end(&sub, from, drag(120.0, 40.0), true).y - from.y).abs() < 0.001);
        assert!((end(&sub, from, drag(40.0, 120.0), true).x - from.x).abs() < 0.001);
        sub.mode = 0;
        sub.aspect = Aspect::Ratio {
            width: 2.0,
            height: 1.0,
        };
        assert_eq!(end(&sub, from, drag(120.0, 75.0), false), drag(150.0, 75.0));
        assert_eq!(end(&sub, from, drag(120.0, 75.0), true), drag(120.0, 120.0));
    }
}
