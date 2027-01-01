//! Where one is on an endless canvas.
//!
//! The picture of an endless canvas is one cell large, and [`View`] says
//! how that cell lies on the screen, as for any other picture. Which cell
//! it is changes as one moves: it is always the one under the middle of
//! the screen, of the level whose cells show at about their own size. So
//! no number ever grows large, and the Hand, the wheel, the dials and the
//! fingers work on the view as they do on any picture.

use egui::{Pos2, Rect, Vec2, pos2, vec2};
use sue_picture::endless::places::Spot;
use sue_picture::endless::{CELL, Cell, Extent, Map};

use crate::view::{View, ZOOM_RANGE};

/// The size of an endless canvas as a picture: one cell.
pub(crate) const SIZE: [u32; 2] = [CELL as u32; 2];

/// Closer than this the view goes on to a level further in, and further
/// away than the other to one further out. They are more than a level
/// apart, so a view at the border does not go back and forth.
const CLOSER: f32 = 1.5;
const FARTHER: f32 = 0.7;

/// How far a new canvas is moved, so that what is drawn there is not cut
/// up by the borders of the cells further out.
const START: f32 = CELL as f32 / 6.0;

/// How far apart two places are seen on the way from one to the other,
/// as a part of the shorter side of the screen.
const BOTH: f64 = 0.35;

/// The least room a drawing is fitted into.
const LEAST_ROOM: f32 = 16.0;

/// `x' = m[0][0] x + m[0][1] y + m[0][2]`, and `y'` by `m[1]`.
pub(crate) type Matrix = [[f64; 3]; 2];

/// First `a`, then `b`.
fn then(a: &Matrix, b: &Matrix) -> Matrix {
    b.map(|[x, y, by]| {
        [
            x * a[0][0] + y * a[1][0],
            x * a[0][1] + y * a[1][1],
            x * a[0][2] + y * a[1][2] + by,
        ]
    })
}

/// Where `m` puts the place `at`.
pub(crate) fn put(m: &Matrix, [x, y]: [f64; 2]) -> [f64; 2] {
    m.map(|[a, b, by]| a * x + b * y + by)
}

/// The share `by`, from 0 to 1, of the way `m` moves, turns and scales
/// things about the one point it leaves where it is: twice a half of it
/// is all of it.
pub(crate) fn share(m: &Matrix, by: f64) -> Matrix {
    let [[a, b, x], [c, d, y]] = *m;
    let scale = (a * d - b * c).abs().sqrt();
    if by >= 1.0 || (a - d).abs() + (b + c).abs() > 1e-6 * scale {
        // Mirrored: there is nothing half way.
        return *m;
    }
    let long = (a.hypot(c).ln() * by).exp();
    let (sin, cos) = (c.atan2(a) * by).sin_cos();
    let (re, im) = (long * cos, long * sin);
    let (u, v) = (a - 1.0, c);
    let size = u * u + v * v;
    let (p, q) = if size < 1e-18 {
        // It only moves.
        (by, 0.0)
    } else {
        let r = re - 1.0;
        ((r * u + im * v) / size, (im * u - r * v) / size)
    };
    [[re, -im, p * x - q * y], [im, re, q * x + p * y]]
}

/// How the screen lies on an endless canvas.
#[derive(Clone, Debug)]
pub(crate) struct Lay {
    pub cell: Cell,
    /// From points of the screen to units of the cell.
    to_cell: Matrix,
    /// Points of the screen to a unit.
    zoom: f64,
}

impl Lay {
    pub fn of(place: &Place, viewport: Rect) -> Self {
        let view = &place.view;
        let zoom = f64::from(view.zoom);
        let (sin, cos) = view.rotation.to_radians().sin_cos();
        let (sin, cos) = (f64::from(sin), f64::from(cos));
        let middle = viewport.center() + view.pan;
        let row = |flip: bool, [x, y]: [f64; 2]| {
            let by = if flip { -1.0 } else { 1.0 } / zoom;
            let (x, y) = (x * by, y * by);
            let shift = x * f64::from(middle.x) + y * f64::from(middle.y);
            [x, y, CELL * 0.5 - shift]
        };
        Self {
            cell: place.cell.clone(),
            to_cell: [row(view.flip_h, [cos, sin]), row(view.flip_v, [-sin, cos])],
            zoom,
        }
    }

    /// How close it is, as [`Place::depth`] says.
    pub fn depth(&self) -> f64 {
        self.cell.level as f64 + self.zoom.log2()
    }

    /// From points of the screen to units of `home`, and how many of
    /// those are a point. `None` when that is too far from here.
    pub fn onto(&self, home: &Cell) -> Option<(Matrix, f64)> {
        let map = self.cell.map(home)?;
        let there = [
            [map.scale, 0.0, map.shift[0]],
            [0.0, map.scale, map.shift[1]],
        ];
        Some((then(&self.to_cell, &there), map.scale / self.zoom))
    }

    /// The cell of `level` the point `pos` of the screen is in.
    pub fn cell_at(&self, level: i64, pos: [f32; 2]) -> Cell {
        let first = self.cell.at_level(level);
        let Some((onto, _)) = self.onto(&first) else {
            return first;
        };
        let by = put(&onto, pos.map(f64::from)).map(|v| (v / CELL).floor());
        first.beside(by.map(|v| v as i64))
    }

    /// Where what is on the screen went when it lies as `to` now. `None`
    /// when that is too far from here.
    pub fn motion(&self, to: &Self) -> Option<Matrix> {
        let (onto, _) = self.onto(&to.cell)?;
        let [[a, b, x], [c, d, y]] = to.to_cell;
        let size = a * d - b * c;
        let back = [
            [d / size, -b / size, (b * y - d * x) / size],
            [-c / size, a / size, (c * x - a * y) / size],
        ];
        Some(then(&onto, &back))
    }
}

/// Whether nothing in `viewport` is anywhere else after `motion`, as far
/// as one can see.
pub(crate) fn is_still(motion: &Matrix, viewport: Rect) -> bool {
    let corners = [viewport.left_top(), viewport.right_bottom()];
    corners.iter().all(|corner| {
        let at = [corner.x, corner.y].map(f64::from);
        let to = put(motion, at);
        (to[0] - at[0]).abs().max((to[1] - at[1]).abs()) < 2e-3
    })
}

/// A view of an endless canvas.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Place {
    /// The cell the view is over.
    pub cell: Cell,
    pub view: View,
}

impl Default for Place {
    /// Where a new canvas starts: at 100 %, in the middle of nowhere in
    /// particular.
    fn default() -> Self {
        let mut view = View {
            fitted: true,
            ..View::default()
        };
        view.pan = Vec2::splat(START);
        Self {
            cell: Cell::new(0, 0, 0),
            view,
        }
    }
}

impl Place {
    /// Goes on to the cell the view is over now. Hands back how places in
    /// the cell it was on read in the new one, if it is another.
    pub fn settle(&mut self, viewport: Rect) -> Option<Map> {
        let before = self.cell.clone();
        // A view cannot be more than a few levels off (`ZOOM_RANGE`).
        for _ in 0..64 {
            let middle = self.view.to_picture(viewport, SIZE, viewport.center());
            let by = [middle.x, middle.y].map(|v| (v / CELL as f32).floor());
            if !by.iter().all(|v| v.abs() < 1e9) {
                break;
            }
            let next = if by != [0.0; 2] {
                self.cell.beside(by.map(|v| v as i64))
            } else if self.view.zoom > CLOSER {
                let half = CELL as f32 * 0.5;
                let by = [middle.x, middle.y].map(|v| i64::from(v >= half));
                self.cell.below(1).beside(by)
            } else if self.view.zoom < FARTHER {
                self.cell.above(1)
            } else {
                break;
            };
            self.go(next, viewport);
        }
        (self.cell != before)
            .then(|| before.map(&self.cell))
            .flatten()
    }

    /// Puts the view over `cell`, a near one, without moving anything on
    /// the screen.
    fn go(&mut self, cell: Cell, viewport: Rect) {
        let Some(map) = cell.map(&self.cell) else {
            return;
        };
        let [x, y] = map.at([CELL * 0.5; 2]);
        let middle = self
            .view
            .to_screen(viewport, SIZE, pos2(x as f32, y as f32));
        self.view.pan = middle - viewport.center();
        self.view.zoom *= map.scale as f32;
        self.cell = cell;
    }

    /// How close it is: 0 at 100 %, one more each time twice as close.
    pub fn depth(&self) -> f64 {
        self.cell.level as f64 + f64::from(self.view.zoom).log2()
    }

    /// The view that shows all of `extent` in `viewport`.
    pub fn around(extent: &Extent, viewport: Rect) -> Option<Self> {
        let extent = extent.settled(CELL)?;
        let [left, top, right, bottom] = extent.rect.map(|v| v as f32);
        let margin = (viewport.width().min(viewport.height()) * 0.09).clamp(12.0, 48.0);
        let room = (viewport.size() - Vec2::splat(margin)).max(Vec2::splat(LEAST_ROOM));
        let zoom = (room.x / (right - left).max(1e-3)).min(room.y / (bottom - top).max(1e-3));
        let mut view = View {
            zoom: zoom.clamp(ZOOM_RANGE.0, ZOOM_RANGE.1),
            fitted: true,
            ..View::default()
        };
        view.center_on(
            viewport,
            SIZE,
            pos2((left + right) * 0.5, (top + bottom) * 0.5),
        );
        let mut place = Self {
            cell: extent.cell,
            view,
        };
        place.settle(viewport);
        Some(place)
    }

    /// Where the place under `corner` of `viewport` in the view `of` is
    /// when this view shows in `area`.
    pub fn seen(&self, area: Rect, of: &Self, viewport: Rect, corner: Pos2) -> Pos2 {
        let at = of.view.to_picture(viewport, SIZE, corner);
        let at = Extent {
            cell: of.cell.clone(),
            rect: [at.x, at.y, at.x, at.y].map(f64::from),
        };
        let [x, y, ..] = at.within(&self.cell).map(|v| v.clamp(-1e7, 1e7) as f32);
        self.view.to_screen(area, SIZE, pos2(x, y))
    }

    /// The view that has what is under `pointer` when this one shows in
    /// `area` in the middle of `viewport`, as close and turned as `like`.
    pub fn going_to(&self, area: Rect, pointer: Pos2, like: &Self, viewport: Rect) -> Self {
        let mut to = self.clone();
        let at = to.view.to_picture(area, SIZE, pointer);
        to.view.center_on(viewport, SIZE, at);
        to.settle(viewport);
        let mut to = to.at_depth(like.depth(), viewport);
        to.look_as(&like.view, viewport);
        to
    }

    /// Turned and mirrored as `like`, about the middle.
    pub fn look_as(&mut self, like: &View, viewport: Rect) {
        if self.view.flip_h != like.flip_h {
            self.view.flip(viewport, SIZE, true);
        }
        if self.view.flip_v != like.flip_v {
            self.view.flip(viewport, SIZE, false);
        }
        self.view.set_rotation(viewport, SIZE, like.rotation);
        self.settle(viewport);
    }

    /// The same middle of the screen, `depth` close (as [`Self::depth`]
    /// counts).
    pub fn at_depth(&self, depth: f64, viewport: Rect) -> Self {
        let mut out = self.clone();
        let levels = depth.floor();
        let zoom = 2.0_f64.powf(depth - levels) as f32;
        let middle = out.view.to_picture(viewport, SIZE, viewport.center());
        let middle = [middle.x, middle.y].map(f64::from);
        let by = levels as i64 - out.cell.level;
        // The cell of that level the middle is in, and where in it.
        let (cell, at) = if by >= 0 {
            let mut cell = out.cell.clone();
            let mut at = middle;
            for _ in 0..by {
                let step = at.map(|v| (v * 2.0 / CELL).floor());
                cell = cell.below(1).beside(step.map(|v| v as i64));
                at = [0, 1].map(|axis| at[axis] * 2.0 - step[axis] * CELL);
            }
            (cell, at)
        } else {
            let mut cell = out.cell.clone();
            let mut at = middle;
            for _ in 0..by.unsigned_abs() {
                let quarter = cell.quarter();
                at = [0, 1].map(|axis| (at[axis] + quarter[axis] as f64 * CELL) * 0.5);
                cell = cell.above(1);
            }
            (cell, at)
        };
        out.cell = cell;
        out.view.zoom = zoom;
        out.view.pan = Vec2::ZERO;
        out.view
            .center_on(viewport, SIZE, pos2(at[0] as f32, at[1] as f32));
        out.settle(viewport);
        out
    }

    /// The view `t` (0 to 1) of the way to `to`: as much closer each
    /// moment, straight at what is in the middle at the end.
    pub fn towards(&self, to: &Self, t: f64, viewport: Rect) -> Self {
        let t = t.clamp(0.0, 1.0);
        if t >= 1.0 {
            return to.clone();
        }
        let (from, end) = (self.depth(), to.depth());
        if end < from {
            // Out: the same way back.
            return to.forth(self, 1.0 - t, viewport);
        }
        self.forth(to, t, viewport)
    }

    /// The stops on the way to `to`, this place first and that one last:
    /// straight there when it is not far off as seen from the one of the
    /// two that is further out, else by way of a place out there that
    /// shows both.
    pub fn way(&self, to: &Self, viewport: Rect) -> Vec<Self> {
        let side = f64::from(viewport.width().min(viewport.height()).max(1.0));
        let far = |depth: f64| {
            let [x, y] = self.away(to, depth, viewport);
            x.hypot(y) / side
        };
        let near = self.depth().min(to.depth());
        if far(near) <= 1.0 {
            return vec![self.clone(), to.clone()];
        }
        let mut depth = near;
        loop {
            let far = far(depth);
            if far <= BOTH * 1.01 {
                break;
            }
            // Too far for a number to say: first a good way out.
            depth -= if far.is_finite() {
                (far / BOTH).log2()
            } else {
                512.0
            };
        }
        vec![self.clone(), self.at_depth(depth, viewport), to.clone()]
    }

    /// How far the middle of `to` is from the one of this place, in points
    /// of a view `depth` close that is upright and not mirrored.
    fn away(&self, to: &Self, depth: f64, viewport: Rect) -> [f64; 2] {
        let level = depth.floor();
        let start = self.at_depth(level, viewport);
        let start = start.middle(viewport, level as i64);
        let there = to.at_depth(level, viewport).middle(viewport, level as i64);
        let scale = 2.0_f64.powf(depth - level);
        [
            (there.0.x.about_less(&start.0.x) * CELL + there.1[0] - start.1[0]) * scale,
            (there.0.y.about_less(&start.0.y) * CELL + there.1[1] - start.1[1]) * scale,
        ]
    }

    /// This place as it is kept under `name`.
    pub fn spot(&self, name: String, viewport: Rect) -> Spot {
        let at = self.view.to_picture(viewport, SIZE, viewport.center());
        Spot {
            name,
            cell: self.cell.clone(),
            at: [at.x, at.y].map(f64::from),
            zoom: f64::from(self.view.zoom),
            turn: f64::from(self.view.rotation),
            flip: [self.view.flip_h, self.view.flip_v],
        }
    }

    /// The place kept as `spot`, in `viewport`.
    pub fn of(spot: &Spot, viewport: Rect) -> Self {
        let mut view = View {
            zoom: (spot.zoom as f32).clamp(ZOOM_RANGE.0, ZOOM_RANGE.1),
            rotation: spot.turn as f32,
            flip_h: spot.flip[0],
            flip_v: spot.flip[1],
            fitted: true,
            ..View::default()
        };
        view.center_on(viewport, SIZE, pos2(spot.at[0] as f32, spot.at[1] as f32));
        let mut out = Self {
            cell: spot.cell.clone(),
            view,
        };
        out.settle(viewport);
        out
    }

    /// [`Self::towards`] a place at least as close.
    fn forth(&self, to: &Self, t: f64, viewport: Rect) -> Self {
        let (from, end) = (self.depth(), to.depth());
        let away = self.away(to, from, viewport);
        // A power of what is left of the way, not of the whole one: that
        // is no number any more after a thousand levels.
        let closer = |part: f64| 1.0 - 2.0_f64.powf((from - end) * part);
        let left = if (end - from).abs() < 1e-6 {
            1.0 - t
        } else {
            closer(1.0 - t) / closer(1.0)
        };
        let depth = from + (end - from) * t;
        let level = depth.floor();
        // The middle at the end, `left` of the way away from the middle
        // of the screen.
        let (cell, at) = to.at_depth(level, viewport).middle(viewport, level as i64);
        let mut view = View {
            zoom: 2.0_f64.powf(depth - level) as f32,
            fitted: true,
            ..View::default()
        };
        view.center_on(viewport, SIZE, pos2(at[0] as f32, at[1] as f32));
        let off = away.map(|v| (v * left).clamp(-1e7, 1e7));
        view.pan += vec2(off[0] as f32, off[1] as f32);
        let mut out = Self { cell, view };
        out.settle(viewport);
        let which = if t < 0.5 { &self.view } else { &to.view };
        let turn = (to.view.rotation - self.view.rotation + 180.0).rem_euclid(360.0) - 180.0;
        let like = View {
            rotation: self.view.rotation + turn * t as f32,
            ..*which
        };
        out.look_as(&like, viewport);
        out
    }

    /// The cell of `level` (near its own) under the middle of the screen,
    /// and where in it the middle is.
    fn middle(&self, viewport: Rect, level: i64) -> (Cell, [f64; 2]) {
        let at = self.view.to_picture(viewport, SIZE, viewport.center());
        let at = [at.x, at.y].map(f64::from);
        let cell = self.cell.at_level(level);
        let Some(map) = self.cell.map(&cell) else {
            return (self.cell.clone(), at);
        };
        let at = map.at(at);
        let by = at.map(|v| (v / CELL).floor());
        (
            cell.beside(by.map(|v| v as i64)),
            [0, 1].map(|axis| at[axis] - by[axis] * CELL),
        )
    }
}

/// How many levels one turn of the zoom dial is: 16 times as close.
const TURN: f64 = 4.0;

/// Where the zoom dial points at `depth`, in degrees from -180 to 180.
pub(crate) fn dial_degrees(depth: f64) -> f64 {
    (depth / TURN * 360.0 + 180.0).rem_euclid(360.0) - 180.0
}

/// How much closer it gets when the zoom dial goes from `from` to `to`
/// degrees, the short way round.
pub(crate) fn dial_times(from: f64, to: f64) -> f32 {
    let turned = (to - from + 180.0).rem_euclid(360.0) - 180.0;
    2.0_f64.powf(turned / 360.0 * TURN) as f32
}

/// How close `depth` is, to be read at a glance: percents near 100 %,
/// then how many times as close, or a scale as on a map.
pub(crate) fn zoom_text(depth: f64) -> String {
    let times = 2.0_f64.powf(depth.abs());
    if (-6.7..13.0).contains(&depth) {
        let percent = 2.0_f64.powf(depth) * 100.0;
        let decimals = usize::from(percent < 10.0);
        return format!("{}%", sue_lang::number(percent, decimals));
    }
    let size = if times < 1e4 {
        sue_lang::number(times, 0)
    } else if times < 1e6 {
        tr!("endless-thousand", value = sue_lang::number(times / 1e3, 1))
    } else if times < 1e9 {
        tr!("endless-million", value = sue_lang::number(times / 1e6, 1))
    } else if times < 1e12 {
        tr!("endless-billion", value = sue_lang::number(times / 1e9, 1))
    } else {
        let digits = (depth.abs() * std::f64::consts::LOG10_2).floor();
        format!("10^{}", sue_lang::number(digits, 0))
    };
    if depth > 0.0 {
        tr!("endless-closer", size = size)
    } else {
        tr!("endless-farther", size = size)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn viewport() -> Rect {
        Rect::from_min_size(pos2(100.0, 50.0), vec2(1200.0, 800.0))
    }

    /// Where a place in `cell` is on the screen.
    fn seen(place: &Place, cell: &Cell, at: [f64; 2]) -> Pos2 {
        let [x, y] = cell.map(&place.cell).unwrap().at(at);
        place
            .view
            .to_screen(viewport(), SIZE, pos2(x as f32, y as f32))
    }

    #[test]
    fn the_wheel_zooms_forever_about_the_pointer() {
        for turned in [0.0, 30.0] {
            let mut place = Place::default();
            place.view.rotation = turned;
            place.view.flip_h = turned > 0.0;
            let pointer = pos2(500.0, 300.0);
            for step in 0..4000 {
                let before = place.clone();
                let under = before.view.to_picture(viewport(), SIZE, pointer);
                let at = [under.x, under.y].map(f64::from);
                place.view.zoom_at(viewport(), SIZE, pointer, 1.1);
                place.settle(viewport());
                let now = seen(&place, &before.cell, at);
                assert!(now.distance(pointer) < 0.05, "{step}: {now:?}");
                assert!((FARTHER..=CLOSER).contains(&place.view.zoom));
                assert!(place.view.pan.length() < 1000.0);
            }
            let deep = place.depth();
            assert!((deep - 4000.0 * 1.1_f64.log2()).abs() < 0.1, "{deep}");
            for _ in 0..8000 {
                place.view.zoom_at(viewport(), SIZE, pointer, 1.0 / 1.1);
                place.settle(viewport());
            }
            assert!((place.depth() + deep).abs() < 0.2);
        }
    }

    #[test]
    fn a_part_of_a_motion_done_over_and_over_is_all_of_it() {
        let (mut from, mut to) = (Place::default(), Place::default());
        from.view.rotation = 10.0;
        to.view.rotation = 50.0;
        to.view.pan += vec2(90.0, -40.0);
        for times in [3.0, 0.4, 1.0] {
            to.view.zoom = from.view.zoom * times;
            let mut far = to.clone();
            far.settle(viewport());
            let lay = Lay::of(&from, viewport());
            let motion = lay.motion(&Lay::of(&far, viewport())).unwrap();
            // It takes what is on the screen along.
            let near = |a: [f64; 2], b: [f64; 2]| (a[0] - b[0]).hypot(a[1] - b[1]) < 0.02;
            for at in [[30.0, 40.0], [500.0, 300.0]] {
                let [was, is] = [&from, &to]
                    .map(|place| seen(place, &Cell::default(), at))
                    .map(|pos| [pos.x, pos.y].map(f64::from));
                assert!(near(put(&motion, was), is), "{times}");
                let third = share(&motion, 1.0 / 3.0);
                let again = put(&third, put(&third, put(&third, was)));
                assert!(near(again, is), "{times}: {again:?} {is:?}");
                assert!(near(put(&share(&motion, 0.0), was), was));
            }
            assert!(!is_still(&motion, viewport()));
            assert!(is_still(&share(&motion, 1e-9), viewport()));
        }
        // Only to the side.
        let aside = [[1.0, 0.0, 12.0], [0.0, 1.0, -8.0]];
        assert_eq!(put(&share(&aside, 0.25), [5.0, 5.0]), [8.0, 3.0]);
        // Where a point of the screen is, in any cell near it.
        let lay = Lay::of(&from, viewport());
        for level in -3..6 {
            let cell = lay.cell_at(level, [640.0, 350.0]);
            let (onto, scale) = lay.onto(&cell).unwrap();
            let at = put(&onto, [640.0, 350.0]);
            assert!(at.iter().all(|v| (0.0..CELL).contains(v)), "{level} {at:?}");
            let point = 2.0_f64.powi(level as i32) / f64::from(from.view.zoom);
            assert!((scale - point).abs() < 1e-6);
        }
    }

    #[test]
    fn a_long_way_sideways_comes_back_to_the_same_cell() {
        let mut place = Place::default();
        for _ in 0..500 {
            place.view.pan += vec2(700.0, -333.0);
            place.settle(viewport());
        }
        assert!(place.cell != Cell::new(0, 0, 0));
        for _ in 0..500 {
            place.view.pan -= vec2(700.0, -333.0);
            place.settle(viewport());
        }
        assert_eq!(place.cell, Cell::new(0, 0, 0));
        assert!((place.view.pan - Place::default().view.pan).length() < 0.1);
    }

    #[test]
    fn a_way_to_another_place_starts_here_and_ends_there() {
        let from = Place::default();
        let mut to = from.at_depth(150.3, viewport());
        to.view.pan += vec2(200.0, 80.0);
        to.view.rotation = 90.0;
        to.settle(viewport());
        for (a, b) in [(&from, &to), (&to, &from)] {
            let near = |x: &Place, y: &Place| {
                let depth = (x.depth() - y.depth()).abs();
                let middle = viewport().center();
                let at = x.view.to_picture(viewport(), SIZE, middle);
                let there = seen(y, &x.cell, [at.x, at.y].map(f64::from));
                assert!(
                    depth < 0.01 && there.distance(middle) < 1.0,
                    "{depth} {there:?}"
                );
            };
            near(&a.towards(b, 0.0, viewport()), a);
            near(&a.towards(b, 1.0, viewport()), b);
            near(&a.towards(b, 0.999_999, viewport()), b);
            // As much closer each moment.
            let half = a.towards(b, 0.5, viewport()).depth();
            assert!((half - (a.depth() + b.depth()) * 0.5).abs() < 0.01);
            // And no leaps on the way.
            let mut last = a.clone();
            for step in 1..=3000 {
                let now = a.towards(b, f64::from(step) / 3000.0, viewport());
                let middle = viewport().center();
                let at = last.view.to_picture(viewport(), SIZE, middle);
                let there = seen(&now, &last.cell, [at.x, at.y].map(f64::from));
                assert!(there.distance(middle) < 40.0, "{step} {there:?}");
                last = now;
            }
        }
    }

    #[test]
    fn far_places_are_gone_to_by_way_of_one_that_shows_both() {
        for deep in [3.0, 40.0, 900.0, 5000.0] {
            // Two places as deep, begun 700 points apart far out.
            let from = Place::default().at_depth(deep, viewport());
            let mut to = Place::default();
            to.view.pan -= vec2(700.0, 0.0);
            to.settle(viewport());
            let to = to.at_depth(deep + 2.5, viewport());
            for (a, b) in [(&from, &to), (&to, &from)] {
                let stops = a.way(b, viewport());
                assert_eq!((&stops[0], stops.len(), &stops[2]), (a, 3, b));
                let out = &stops[1];
                assert!((-2.0..0.0).contains(&out.depth()), "{}", out.depth());
                let [x, y] = out.away(b, out.depth(), viewport());
                assert!((270.0..290.0).contains(&x.hypot(y)), "{x} {y}");
                // Each part of the way starts and ends at its stops.
                for pair in stops.windows(2) {
                    let end = pair[0].towards(&pair[1], 0.999_999, viewport());
                    let [x, y] = end.away(&pair[1], pair[1].depth(), viewport());
                    assert!(x.hypot(y) < 1.0, "{deep}: {x} {y}");
                }
            }
        }
        // What shows from here is gone to straight.
        let from = Place::default();
        let deep = from.at_depth(80.0, viewport());
        assert_eq!(from.way(&deep, viewport()), [from.clone(), deep.clone()]);
        assert_eq!(deep.way(&from, viewport()).len(), 2);
    }

    #[test]
    fn a_kept_place_is_where_it_was_also_in_another_window() {
        let mut place = Place::default().at_depth(77.4, viewport());
        place.view.pan += vec2(31.0, -12.0);
        place.look_as(
            &View {
                rotation: 33.0,
                flip_h: true,
                ..View::default()
            },
            viewport(),
        );
        let spot = place.spot("Here".to_owned(), viewport());
        let back = Place::of(&spot, viewport());
        assert_eq!(back.cell, place.cell);
        assert!((back.view.pan - place.view.pan).length() < 0.01);
        assert_eq!(back.view.rotation, place.view.rotation);
        assert_eq!((back.view.flip_h, back.view.flip_v), (true, false));
        let small = Rect::from_min_size(pos2(0.0, 0.0), vec2(390.0, 700.0));
        let there = Place::of(&spot, small);
        assert!((there.depth() - place.depth()).abs() < 1e-3);
        let same = there.spot("Here".to_owned(), small);
        assert_eq!(same.cell, spot.cell);
        assert!((0..2).all(|axis| (same.at[axis] - spot.at[axis]).abs() < 0.01));
    }

    #[test]
    fn a_turn_of_the_dial_is_sixteen_times_closer() {
        let mut depth = 0.0;
        for _ in 0..36 {
            let from = dial_degrees(depth);
            depth += f64::from(dial_times(from, dial_degrees(depth + 10.0 / 90.0))).log2();
        }
        assert!((depth - 4.0).abs() < 1e-3, "{depth}");
        assert!((dial_times(175.0, -175.0).log2() - 10.0 / 90.0).abs() < 1e-5);
    }

    #[test]
    fn the_zoom_reads_in_plain_words() {
        for (depth, text) in [
            (0.0, "100%"),
            (1.0, "200%"),
            (-1.0, "50%"),
            (-5.0, "3.1%"),
            (13.0, "x 8,192"),
            (20.0, "x 1.0 million"),
            (-20.0, "1 : 1.0 million"),
            (1000.0, "x 10^301"),
        ] {
            assert_eq!(zoom_text(depth), text);
        }
    }
}
