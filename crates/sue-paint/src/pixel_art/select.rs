//! Selecting whole pixels: the boxes, ellipses and pens of the Selection
//! area tool with anti-aliasing off.

use sue_brush::pixel::{PixelShape, PixelTip};

use crate::brush::AntiAlias;
use crate::pixel::shape::{Block, box_ends};
use crate::select::Selection;
use crate::tools::{SubTool, Tool};

/// The pixels a rectangle or ellipse selection dragged from `from` to `to`
/// (picture pixels) covers, those under both ends with them; `None` for a
/// sub tool that softens its edge, or selects otherwise.
pub(crate) fn dragged(sub: &SubTool, from: [f32; 2], to: [f32; 2]) -> Option<Block> {
    if sub.tool != Tool::Select || sub.area_aa != AntiAlias::None || sub.mode > 1 {
        return None;
    }
    let [a, b] = box_ends(from, to).map(|end| end.map(|v| v as i32));
    let area = [
        a[0].min(b[0]),
        a[1].min(b[1]),
        a[0].max(b[0]),
        a[1].max(b[1]),
    ];
    Some(if sub.mode == 1 {
        Block::ellipse(area)
    } else {
        Block::rounded(area, 0.0)
    })
}

/// Paints the line between `ends` into `selection`, or out of it, with the
/// selection pen `sub`; `false` for one that softens its edge, which has
/// painted nothing.
pub(crate) fn pen(
    selection: &mut Selection,
    sub: &SubTool,
    ends: [[f32; 2]; 2],
    add: bool,
) -> bool {
    let hard = sub.tip.hardness > 0.99 && sub.tip.opacity >= 1.0;
    if sub.area_aa != AntiAlias::None || !hard {
        return false;
    }
    let tip = PixelTip {
        shape: PixelShape::Round,
        ..PixelTip::default()
    };
    let size = sub.tip.size;
    let (mask, path) = (tip.pixels(size), tip.trace(size, &ends));
    // Big tips so far apart that no step between two of them shows.
    let apart = (size.max(1.0).sqrt() as usize).max(1);
    for at in path.iter().step_by(apart).chain(path.last()) {
        selection.stamp(&mask, *at, add);
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sub(mode: u8, size: f32) -> SubTool {
        let tools = Tool::Select.sub_tools();
        let mut sub = tools.into_iter().find(|sub| sub.mode == mode).unwrap();
        sub.area_aa = AntiAlias::None;
        sub.tip.size = size;
        sub
    }

    #[test]
    fn a_drag_selects_the_pixels_under_both_its_ends() {
        let (from, to) = ([6.7, 3.2], [2.1, 1.9]);
        let block = dragged(&sub(0, 1.0), from, to).unwrap();
        assert_eq!(block.bounds(), [2, 1, 7, 4]);
        // Within one pixel: that pixel.
        let block = dragged(&sub(1, 1.0), [4.6, 4.7], [4.8, 4.9]).unwrap();
        assert_eq!(block.bounds(), [4, 4, 5, 5]);
        // A soft edge is made elsewhere.
        let mut soft = sub(1, 1.0);
        soft.area_aa = AntiAlias::Weak;
        assert_eq!(dragged(&soft, from, to), None);
    }

    #[test]
    fn the_selection_pen_covers_whole_pixels() {
        for size in [1.0, 4.0, 20.0, 90.0] {
            let mut selection = Selection::new(200, 120);
            let (pen_sub, eraser) = (sub(4, size), sub(5, size));
            let ends = [[60.3, 50.9], [131.8, 70.2]];
            assert!(pen(&mut selection, &pen_sub, ends, true));
            let mask = selection.mask();
            assert!(mask.iter().all(|value| matches!(value, 0 | 255)));
            // As thick as the pen, all along.
            let column = |x: usize| (0..120).filter(|y| mask[y * 200 + x] == 255).count();
            for x in 62..130 {
                assert!(column(x) as f32 >= size * 0.99, "{size} at {x}");
            }
            // Erased along the same way nothing is left.
            assert!(pen(&mut selection, &eraser, ends, false));
            assert!(selection.is_empty(), "{size}");
        }
        let mut soft = sub(4, 9.0);
        soft.area_aa = AntiAlias::Weak;
        let mut selection = Selection::new(20, 20);
        assert!(!pen(&mut selection, &soft, [[3.0, 3.0]; 2], true));
        assert!(selection.is_empty());
    }
}
