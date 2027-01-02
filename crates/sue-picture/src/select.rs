//! Selections: a coverage mask over the picture that brushes, fills,
//! clears and filters stay inside. Rectangles, ellipses and lasso shapes
//! replace, add to, subtract from or intersect the mask; a layer's pixels
//! become a selection by their alpha.

mod mask;

pub(crate) use mask::{Part, SIDE, cut};
pub use mask::{Run, Selection};

/// The Selection area tool's Shrink selection sub tool's mode: a lasso
/// whose selection shrinks to what is drawn inside it.
pub const SHRINK_SELECTION: u8 = 6;

/// The shape a selection or figure drag keeps (Clip Studio Paint's
/// Aspect).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Aspect {
    /// Any shape.
    #[default]
    Free,
    /// As wide as tall.
    Square,
    /// `width` to `height`.
    Ratio {
        /// Parts across.
        width: f32,
        /// Parts down.
        height: f32,
    },
}

impl Aspect {
    /// Its stable name in saved settings (a ratio adds its numbers).
    #[must_use]
    pub fn id(self) -> String {
        match self {
            Self::Free => "free".to_owned(),
            Self::Square => "square".to_owned(),
            Self::Ratio { width, height } => format!("ratio {width} {height}"),
        }
    }

    /// The aspect named `id` ([`Self::id`]).
    #[must_use]
    pub fn from_id(id: &str) -> Option<Self> {
        let mut words = id.split_whitespace();
        match words.next()? {
            "free" => Some(Self::Free),
            "square" => Some(Self::Square),
            "ratio" => {
                let width: f32 = words.next()?.parse().ok()?;
                let height: f32 = words.next()?.parse().ok()?;
                (width > 0.0 && height > 0.0).then_some(Self::Ratio { width, height })
            }
            _ => None,
        }
    }

    /// Where a drag from `from` to `to` ends once it keeps this shape: the
    /// longer side rules, and the corner stays on the side it was dragged
    /// to.
    #[must_use]
    pub fn constrain(self, from: [f32; 2], to: [f32; 2]) -> [f32; 2] {
        let (rw, rh) = match self {
            Self::Free => return to,
            Self::Square => (1.0, 1.0),
            Self::Ratio { width, height } => (width.max(1e-3), height.max(1e-3)),
        };
        let (dx, dy) = (to[0] - from[0], to[1] - from[1]);
        // The size that holds the drag: whichever side asks more.
        let scale = (dx.abs() / rw).max(dy.abs() / rh);
        let sign = |value: f32| if value < 0.0 { -1.0 } else { 1.0 };
        [
            from[0] + sign(dx) * rw * scale,
            from[1] + sign(dy) * rh * scale,
        ]
    }
}

/// Shrink selection: of the area `inside` (one byte a pixel, a lasso's
/// inside) only what is drawn in it, by `reference` (straight RGBA8
/// picture pixels of `size`): the clear pixels joined to the lasso's rim
/// fall away, so the selection hugs the drawing's outline and keeps the
/// clear holes the drawing closes in.
#[must_use]
pub fn shrink_to_drawn(inside: &[u8], reference: &[u8], size: [u32; 2]) -> Vec<u8> {
    let [width, height] = size;
    let count = width as usize * height as usize;
    if inside.len() < count || reference.len() < count * 4 {
        return vec![0; count];
    }
    let clear = |index: usize| reference[index * 4 + 3] < 8;
    let mut outside = vec![false; count];
    let mut stack: Vec<usize> = Vec::new();
    // Clear pixels inside that touch the outside (or the picture's edge).
    for index in 0..count {
        if inside[index] == 0 || !clear(index) {
            continue;
        }
        let (x, y) = (index % width as usize, index / width as usize);
        let rim = x == 0
            || y == 0
            || x + 1 == width as usize
            || y + 1 == height as usize
            || inside[index - 1] == 0
            || inside[index + 1] == 0
            || inside[index - width as usize] == 0
            || inside[index + width as usize] == 0;
        if rim {
            stack.push(index);
        }
    }
    while let Some(index) = stack.pop() {
        if outside[index] || inside[index] == 0 || !clear(index) {
            continue;
        }
        outside[index] = true;
        let (x, y) = (index % width as usize, index / width as usize);
        if x > 0 {
            stack.push(index - 1);
        }
        if x + 1 < width as usize {
            stack.push(index + 1);
        }
        if y > 0 {
            stack.push(index - width as usize);
        }
        if y + 1 < height as usize {
            stack.push(index + width as usize);
        }
    }
    (0..count)
        .map(|index| if outside[index] { 0 } else { inside[index] })
        .collect()
}

/// How a new shape combines with the selection.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Op {
    /// The shape alone.
    #[default]
    Replace,
    /// The selection plus the shape.
    Add,
    /// The selection minus the shape.
    Subtract,
    /// Where both overlap.
    Intersect,
}

impl Op {
    /// Every operation.
    pub const ALL: [Self; 4] = [Self::Replace, Self::Add, Self::Subtract, Self::Intersect];

    /// What people read.
    #[must_use]
    pub fn label(self) -> String {
        match self {
            Self::Replace => tr!("new-2"),
            Self::Add => tr!("add-2"),
            Self::Subtract => tr!("subtract"),
            Self::Intersect => tr!("intersect"),
        }
    }
}

/// The most of `values` within `reach` along each of `lanes` lanes of
/// `length` values: lane `n` starts at `n * step[0]` and walks by
/// `step[1]`. A window that slides with a queue of the falling maxima, so
/// the cost does not grow with `reach`.
fn widest(values: &[u8], lanes: usize, length: usize, step: [usize; 2], reach: usize) -> Vec<u8> {
    let mut out = values.to_vec();
    let mut queue = std::collections::VecDeque::with_capacity(length);
    for lane in 0..lanes {
        let at = |index: usize| lane * step[0] + index * step[1];
        queue.clear();
        let mut next = 0;
        for index in 0..length {
            let last = (index + reach).min(length - 1);
            while next <= last {
                while queue
                    .back()
                    .is_some_and(|back: &usize| values[at(*back)] <= values[at(next)])
                {
                    queue.pop_back();
                }
                queue.push_back(next);
                next += 1;
            }
            while queue.front().is_some_and(|front| *front + reach < index) {
                queue.pop_front();
            }
            if let Some(front) = queue.front() {
                out[at(index)] = values[at(*front)];
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use sue_core::RasterTile2D;

    use super::*;

    #[test]
    fn a_soft_dab_is_full_in_its_middle_and_never_past_its_density() {
        let mut soft = Selection::new(40, 40);
        soft.dab([20.0, 20.0], 10.0, 0.2, 0.5, true);
        let at = |s: &Selection, x: u32| s.mask()[(20 * 40 + x) as usize];
        assert_eq!(at(&soft, 20), 128, "half selected in the middle");
        assert!(
            at(&soft, 27) > 0 && at(&soft, 27) < at(&soft, 22),
            "falls off"
        );
        assert_eq!(at(&soft, 31), 0, "nothing past the rim");
        // Laid again it stays at its density.
        soft.dab([20.0, 20.0], 10.0, 0.2, 0.5, true);
        assert_eq!(at(&soft, 20), 128);
        let mut hard = Selection::new(40, 40);
        hard.dab([20.0, 20.0], 10.0, 1.0, 1.0, true);
        let mut disc = Selection::new(40, 40);
        disc.disc([20.0, 20.0], 10.0, true);
        assert_eq!(hard.mask(), disc.mask());
    }

    #[test]
    fn selections_grow_shrink_soften_paint_and_pick_colors() {
        let mut square = Selection::new(40, 40);
        square.rect([10, 10, 30, 30], Op::Replace);
        let grown = square.expanded(4.0);
        assert_eq!(grown.at(7, 20), 1.0, "three pixels out");
        assert_eq!(grown.at(3, 20), 0.0, "past the growth");
        assert!(grown.at(7, 7) < 1.0, "round at the corners");
        let shrunk = square.shrunk(4.0);
        assert_eq!(shrunk.at(15, 20), 1.0);
        assert_eq!(shrunk.at(11, 20), 0.0, "drawn in");
        assert!(!shrunk.is_empty());
        let soft = square.blurred(4.0);
        let edge = soft.at(10, 20);
        assert!(edge > 0.2 && edge < 0.8, "{edge}");
        assert_eq!(soft.at(20, 20), 1.0);
        // The selection pen and its eraser.
        let mut painted = Selection::new(40, 40);
        painted.disc([20.0, 20.0], 5.0, true);
        assert_eq!(painted.at(20, 20), 1.0);
        assert_eq!(painted.at(30, 20), 0.0);
        painted.disc([20.0, 20.0], 2.0, false);
        assert_eq!(painted.at(20, 20), 0.0, "erased in the middle");
        assert_eq!(painted.at(23, 20), 1.0);
        // Select Color Gamut: the red pixels, near enough.
        let mut pixels = vec![255_u8; 4 * 4 * 4];
        pixels[..4].copy_from_slice(&[250, 10, 0, 255]);
        let red = Selection::of_color(&pixels, 4, 4, [255, 0, 0], 0.1);
        assert_eq!(red.at(0, 0), 1.0);
        assert_eq!(red.at(1, 0), 0.0);
    }

    #[test]
    fn a_square_expansion_keeps_square_corners() {
        let mut square = Selection::new(40, 40);
        square.rect([10, 10, 30, 30], Op::Replace);
        let grown = square.expanded_square(4.0);
        assert_eq!(grown.at(6, 20), 1.0, "four pixels out");
        assert_eq!(grown.at(5, 20), 0.0, "past the growth");
        assert_eq!(grown.at(6, 6), 1.0, "square at the corners");
        assert_eq!(grown.at(5, 6), 0.0);
        assert!(
            square.expanded(4.0).at(6, 6) < 1.0,
            "the round one is round"
        );
        assert_eq!(square.expanded_square(0.0).mask(), square.mask());
        // Partial coverage keeps its own value.
        let soft = Selection::from_mask(5, 1, [0, 0, 128, 0, 0]).expect("a mask");
        let grown = soft.expanded_square(1.0);
        assert_eq!(grown.mask(), [0, 128, 128, 128, 0]);
    }

    #[test]
    fn shapes_combine_and_invert() {
        let mut selection = Selection::new(20, 10);
        assert!(selection.is_empty());
        assert_eq!(selection.bounds(), None);
        selection.rect([2, 2, 8, 6], Op::Replace);
        assert_eq!(selection.bounds(), Some([2, 2, 8, 6]));
        selection.rect([6, 4, 12, 8], Op::Add);
        assert_eq!(selection.bounds(), Some([2, 2, 12, 8]));
        selection.rect([0, 0, 4, 10], Op::Subtract);
        assert_eq!(selection.at(3, 3), 0.0);
        assert_eq!(selection.at(5, 3), 1.0);
        selection.rect([5, 0, 7, 10], Op::Intersect);
        assert_eq!(selection.bounds(), Some([5, 2, 7, 8]));
        selection.invert();
        assert_eq!(selection.at(0, 0), 1.0);
        assert_eq!(selection.at(5, 3), 0.0);
        assert_eq!(selection.at(99, 99), 0.0, "outside the picture");
    }

    #[test]
    fn ellipses_and_lassos_fill_their_inside() {
        let mut selection = Selection::new(40, 40);
        selection.ellipse([0.0, 0.0, 40.0, 40.0], Op::Replace);
        assert_eq!(selection.at(20, 20), 1.0);
        assert_eq!(selection.at(1, 1), 0.0);
        let mut lasso = Selection::new(40, 40);
        lasso.polygon(&[[0.0, 0.0], [40.0, 0.0], [0.0, 40.0]], Op::Replace);
        assert_eq!(lasso.at(5, 5), 1.0);
        assert_eq!(lasso.at(35, 35), 0.0);
        assert_eq!(lasso.bounds().map(|b| b[0]), Some(0));
    }

    #[test]
    fn outlines_follow_the_edge() {
        let mut selection = Selection::new(10, 10);
        selection.rect([2, 3, 6, 7], Op::Replace);
        let edges = selection.edges();
        assert_eq!(edges.len(), 4, "one run per side: {edges:?}");
        assert!(edges.contains(&[[2.0, 3.0], [6.0, 3.0]]));
        assert!(edges.contains(&[[6.0, 3.0], [6.0, 7.0]]));
        let alpha = RasterTile2D::from_bytes(
            2,
            1,
            sue_core::PixelFormat::Rgba8,
            vec![0, 0, 0, 255, 0, 0, 0, 0],
        )
        .unwrap();
        let from = Selection::from_alpha(&alpha);
        assert_eq!((from.at(0, 0), from.at(1, 0)), (1.0, 0.0));
    }

    #[test]
    fn aspect_keeps_the_shape_of_a_drag() {
        assert_eq!(
            Aspect::Free.constrain([0.0, 0.0], [30.0, 10.0]),
            [30.0, 10.0]
        );
        assert_eq!(
            Aspect::Square.constrain([10.0, 10.0], [40.0, 20.0]),
            [40.0, 40.0],
            "the longer side rules"
        );
        assert_eq!(
            Aspect::Square.constrain([10.0, 10.0], [0.0, -30.0]),
            [-30.0, -30.0],
            "up and left stay up and left"
        );
        let wide = Aspect::Ratio {
            width: 16.0,
            height: 9.0,
        };
        let [x, y] = wide.constrain([0.0, 0.0], [32.0, 2.0]);
        assert_eq!((x, y), (32.0, 18.0));
        for aspect in [Aspect::Free, Aspect::Square, wide] {
            assert_eq!(Aspect::from_id(&aspect.id()), Some(aspect));
        }
        assert_eq!(Aspect::from_id("ratio 0 2"), None);
        assert_eq!(Aspect::from_id("round"), None);
    }

    #[test]
    fn shrink_selection_hugs_what_is_drawn_inside_the_lasso() {
        // A 30 by 30 picture with a drawn ring from 10 to 19 (a clear hole
        // in it) and a dot outside the lasso.
        let size = [30_u32, 30_u32];
        let mut reference = vec![0_u8; 30 * 30 * 4];
        for y in 10..20_usize {
            for x in 10..20_usize {
                let hole = (13..17).contains(&x) && (13..17).contains(&y);
                if !hole {
                    reference[(y * 30 + x) * 4 + 3] = 255;
                }
            }
        }
        reference[(2 * 30 + 2) * 4 + 3] = 255;
        let mut lasso = Selection::new(30, 30);
        lasso.polygon(
            &[[5.0, 5.0], [25.0, 5.0], [25.0, 25.0], [5.0, 25.0]],
            Op::Replace,
        );
        let shrunk = shrink_to_drawn(&lasso.mask(), &reference, size);
        let at = |x: usize, y: usize| shrunk[y * 30 + x];
        assert_eq!(at(10, 10), 255, "the drawing");
        assert_eq!(at(14, 14), 255, "a hole it closes in stays");
        assert_eq!(at(7, 7), 0, "clear around it falls away");
        assert_eq!(at(2, 2), 0, "outside the lasso stays out");
        assert_eq!(shrunk.iter().filter(|value| **value != 0).count(), 100);
        // A lasso round nothing drawn selects nothing.
        let empty = shrink_to_drawn(&lasso.mask(), &vec![0; 30 * 30 * 4], size);
        assert!(empty.iter().all(|value| *value == 0));
    }
}
