//! The endless canvas from the outside: places, lines, files, tiles.

use std::collections::HashSet;
use std::sync::Arc;

use sue_core::{Arena, Color, EntityId, ReversibleTransaction, SueFile};
use sue_model::picture::{self, LayerKind};

use super::cell::{Cell, Whole};
use super::line::{Kind, Knot, Line};
use super::live::{self, Live};
use super::tile::{self, SIDE, Shown, WHOLE};
use super::under::Under;
use super::{CELL, World, corners, fitted, outline, store};

/// A document with one endless canvas.
pub(super) struct Page {
    pub arena: Arena,
    pub picture: EntityId,
    pub layer: EntityId,
    pub world: World,
    pub done: Vec<super::super::doc::Edit>,
}

impl Page {
    pub fn new() -> Self {
        let mut arena = Arena::new();
        let (mut edit, picture) = store::create("World", Color::srgb8(255, 255, 255)).unwrap();
        edit.apply(&mut arena).unwrap();
        let layer = picture::layers(&arena, picture)
            .into_iter()
            .find(|id| LayerKind::of(arena.get_by_id(*id).unwrap()) == LayerKind::Raster)
            .unwrap();
        let mut world = World::default();
        world.follow(&arena, picture);
        Self {
            arena,
            picture,
            layer,
            world,
            done: Vec::new(),
        }
    }

    pub fn put(&mut self, cell: &Cell, mut line: Line) -> i64 {
        line.order = self.world.next(self.layer);
        if line.part > 1 {
            // Right after the part before it.
            line.order += i64::from(line.part) - 1 - Line::ROOM;
        }
        let order = line.order;
        let (cell, line) = store::settled(cell, line);
        assert!(line.is_whole());
        let known = self.world.entity(self.layer, &cell);
        let (mut edit, _) = store::add(
            super::super::doc::Edit::new("Line"),
            self.layer,
            known,
            &cell,
            &[line],
        );
        edit.apply(&mut self.arena).unwrap();
        self.done.push(edit);
        self.follow();
        order
    }

    pub fn follow(&mut self) {
        self.world.follow(&self.arena, self.picture);
    }

    /// Puts `line` down as on a raster layer: it becomes pixels.
    pub fn paint(&mut self, cell: &Cell, line: Line) {
        let order = self.put(cell, line);
        // It is in no history, only the pixels are.
        self.done.pop();
        self.melt(&[order], 0);
    }

    /// The lines `orders` become pixels, as one step.
    pub fn melt(&mut self, orders: &[i64], finer: u32) {
        let orders: HashSet<i64> = orders.iter().copied().collect();
        let made = (self.world.melt(self.layer, Some(&orders), finer).iter())
            .map(|job| job.run(&|| false).unwrap())
            .collect();
        let homes: HashSet<EntityId> = (self.world.numbered(self.layer, &orders).iter())
            .filter_map(|(home, _)| self.world.entity(self.layer, home))
            .collect();
        let (edit, _) = super::melt::put(&mut self.arena, self.layer, "Paint", made).unwrap();
        for home in homes {
            store::remove(&self.arena, super::super::doc::Edit::new(""), home, &orders)
                .apply(&mut self.arena)
                .unwrap();
        }
        self.done.push(edit);
        self.follow();
    }

    pub fn pixels(&self, cell: &Cell) -> Vec<u8> {
        tile::paint(&self.world, cell, Some(self.layer)).pixels(WHOLE)
    }

    /// The gray of the pixel over unit `[x, y]` of `cell`.
    pub fn gray(&self, cell: &Cell, [x, y]: [usize; 2]) -> u8 {
        self.pixels(cell)[((y + 1) * SIDE + x + 1) * 4 + 1]
    }
}

pub(super) fn line(color: [f32; 3], knots: Vec<Knot>) -> Line {
    Line {
        order: 0,
        part: 0,
        kind: Kind::Ink,
        color,
        opacity: 1.0,
        hardness: 1.0,
        knots,
        brushed: None,
    }
}

/// How a soft one looks, without a way.
pub(super) fn soft_line() -> Line {
    Line {
        hardness: 0.2,
        ..line(BLACK, Vec::new())
    }
}

pub(super) const BLACK: [f32; 3] = [0.0; 3];
const RED: [f32; 3] = [1.0, 0.0, 0.0];

pub(super) fn straight(from: [f64; 2], to: [f64; 2], radius: f64) -> Vec<Knot> {
    corners(&[Knot::new(from, radius), Knot::new(to, radius)])
}

/// Saves a tile when `SUE_SHOT_DIR` names a folder.
fn shot(name: &str, pixels: &[u8]) {
    if let Some(dir) = std::env::var_os("SUE_SHOT_DIR") {
        let bytes = sue_io::encode_png_rgba(SIDE as u32, SIDE as u32, pixels).unwrap();
        std::fs::write(
            std::path::Path::new(&dir).join(format!("{name}.png")),
            bytes,
        )
        .unwrap();
    }
}

#[test]
fn whole_numbers_of_any_length_count_right() {
    let small: Vec<i64> = vec![0, 1, -1, 2, -2, 511, -512, i64::MAX, i64::MIN, 1 << 40];
    for value in &small {
        let whole = Whole::from(*value);
        for by in [0, 1, 5, 31, 63, 64, 65, 200, 1000] {
            let far = whole.doubled(by);
            assert_eq!(far.halved(by), whole, "{value} {by}");
            assert_eq!(Whole::from_bytes(&far.to_bytes()), far);
            if by > 0 {
                assert_eq!(far.odd(), 0);
                assert_eq!(far.plus(1).odd(), 1);
                assert_eq!(far.plus(1).halved(by), whole);
                // Halving rounds down on both sides of nothing.
                assert_eq!(far.plus(-1).halved(by), whole.plus(-1));
            }
            assert_eq!(far.plus(7).less(&far), Some(7));
            assert_eq!(far.less(&far.plus(9)), Some(-9));
            assert!(far.plus(1) > far && far.plus(-1) < far);
            assert_eq!(far.plus(5).plus(-5), far);
        }
        for other in &small {
            assert_eq!(whole.cmp(&Whole::from(*other)), value.cmp(other));
            assert_eq!(whole.less(&Whole::from(*other)), value.checked_sub(*other));
        }
    }
    let far = Whole::from(3).doubled(500);
    assert_eq!(far.less(&Whole::ZERO), None);
    let near = far.about_less(&Whole::ZERO) / (3.0 * 2.0_f64.powi(500));
    assert!((near - 1.0).abs() < 1e-12);
    let back = Whole::ZERO.about_less(&far) / (3.0 * 2.0_f64.powi(500));
    assert!((back + 1.0).abs() < 1e-12);
}

#[test]
fn cells_find_their_way_up_and_down() {
    let cell = Cell::new(400, Whole::from(-7).doubled(390).plus(12_345), 3);
    let mut down = cell.clone();
    for (right, below) in [(1, 0), (0, 1), (1, 1), (0, 0)] {
        down = down.below(1).beside([right, below]);
        assert_eq!(down.quarter(), [right as usize, below as usize]);
    }
    assert_eq!(down.above(4), cell);
    assert_eq!(Cell::from_bytes(&down.to_bytes()), Some(down.clone()));
    // A place reads the same both ways.
    let map = cell.map(&down).unwrap();
    let back = down.map(&cell).unwrap();
    for at in [[0.0, 0.0], [511.25, 17.5], [-300.0, 4000.0]] {
        assert_eq!(back.at(map.at(at)), at);
    }
    assert_eq!(cell.at_level(396), cell.above(4));
    assert!(cell.map(&cell.above(80)).is_none());
}

#[test]
fn a_drawn_way_becomes_a_few_curves_that_stay_near_it() {
    let points: Vec<Knot> = (0..=600)
        .map(|at| {
            let t = f64::from(at) / 600.0;
            Knot::new(
                [t * 700.0, 200.0 + 90.0 * (t * 9.0).sin()],
                4.0 + 3.0 * (t * 5.0).cos(),
            )
        })
        .collect();
    let knots = fitted(&points);
    assert!(knots.len() < 90, "{} knots", knots.len());
    let line = line(BLACK, knots);
    // Every point of the way is on a curve, and as wide.
    for point in &points {
        let near = line
            .pieces()
            .flat_map(|piece| {
                (0..=640).map(move |t| super::line::along(&piece, f64::from(t) / 640.0))
            })
            .map(|knot| {
                let far = (knot.at[0] - point.at[0]).hypot(knot.at[1] - point.at[1]);
                (far, (knot.radius - point.radius).abs())
            })
            .min_by(|a, b| a.0.total_cmp(&b.0))
            .unwrap();
        assert!(near.0 < 0.5 && near.1 < 0.25, "{near:?}");
    }
    // Curves meet without a kink.
    for knots in line.knots.windows(3).skip(1).step_by(2) {
        let [a, b, c] = [knots[0].at, knots[1].at, knots[2].at];
        let (p, q) = ([b[0] - a[0], b[1] - a[1]], [c[0] - b[0], c[1] - b[1]]);
        let turn = (p[0] * q[1] - p[1] * q[0]).atan2(p[0] * q[0] + p[1] * q[1]);
        assert!(turn.abs() < 0.03, "{turn}");
    }
    // A corner stays one, and a dot is a line too.
    let corner: Vec<Knot> = (0..=40)
        .map(|at| Knot::new([f64::from(at.min(20)), f64::from((at - 20).max(0))], 1.0))
        .collect();
    assert!(fitted(&corner).iter().any(|knot| knot.at == [20.0, 0.0]));
    assert_eq!(fitted(&[Knot::new([3.0, 4.0], 2.0)]).len(), 3);
    assert!(fitted(&[]).is_empty());
}

#[test]
fn undo_and_a_saved_file_give_the_same_lines_back() {
    let mut page = Page::new();
    let mut cells = vec![Cell::new(0, 0, 0)];
    for by in [1_u32, 9, 60, 400] {
        let last = cells.last().unwrap();
        cells.push(last.below(by).beside([5, -3]));
        cells.push(Cell::new(-i64::from(by), -1, 0));
    }
    for (at, cell) in cells.iter().enumerate() {
        for step in 0..3 {
            let x = 30.0 + 40.0 * f64::from(step);
            let mut one = line(RED, straight([x, 20.0], [x + 9.0, 400.0], 3.0));
            one.kind = [Kind::Ink, Kind::Erase, Kind::Shape, Kind::Hole][(at + step as usize) % 4];
            one.hardness = 0.5;
            one.opacity = 0.75;
            one.knots[2].strength = 0.5;
            one.part = step;
            page.put(cell, one);
        }
    }
    let all = |world: &World| {
        let mut out: Vec<(Cell, Line)> = world
            .shown()
            .map(|(home, line)| ((**home).clone(), (**line).clone()))
            .collect();
        out.sort_by_key(|(_, line)| line.order);
        out
    };
    let full = all(&page.world);
    assert_eq!(full.len(), cells.len() * 3);

    let mut file = SueFile::new();
    file.set_arena(&page.arena);
    let arena = SueFile::from_bytes(&file.to_bytes())
        .unwrap()
        .arena(&sue_model::registry())
        .unwrap();
    assert!(store::is_endless(&arena, page.picture));
    let mut world = World::default();
    world.follow(&arena, page.picture);
    assert_eq!(all(&world), full);

    // Undo all of it, a step at a time, then redo all of it.
    let mut done = std::mem::take(&mut page.done);
    for (at, edit) in done.iter_mut().enumerate().rev() {
        edit.revert(&mut page.arena).unwrap();
        page.follow();
        assert_eq!(all(&page.world), full[..at]);
    }
    assert!(store::cells(&page.arena, page.layer).is_empty());
    for edit in &mut done {
        edit.apply(&mut page.arena).unwrap();
        page.follow();
    }
    assert_eq!(all(&page.world), full);

    // A file that was opened takes more, and gives some up.
    let mut page = Page {
        arena,
        world,
        done: Vec::new(),
        ..page
    };
    let first = page.world.entity(page.layer, &cells[0]).unwrap();
    let mut gone = store::remove(
        &page.arena,
        super::super::doc::Edit::new("Erase"),
        first,
        &[0, 2].map(|at| full[at].1.order).into(),
    );
    gone.apply(&mut page.arena).unwrap();
    page.follow();
    assert_eq!(page.world.lines(), full.len() - 2);
    gone.revert(&mut page.arena).unwrap();
    page.follow();
    assert_eq!(all(&page.world), full);
}

#[test]
fn a_line_is_as_wide_and_strong_as_it_was_drawn() {
    let mut page = Page::new();
    let cell = Cell::new(0, 0, 0);
    page.put(
        &cell,
        line(BLACK, straight([100.0, 100.0], [400.0, 100.0], 5.0)),
    );
    let pixels = page.pixels(&cell);
    let down = |x: usize| -> f64 {
        (0..SIDE)
            .map(|y| 1.0 - f64::from(pixels[(y * SIDE + x) * 4]) / 255.0)
            .sum()
    };
    for x in [150, 250, 390] {
        assert!((down(x) - 10.0).abs() < 0.05, "{}", down(x));
    }
    assert!(down(90) < 0.01 && down(412) < 0.01);
    // Seen from further out it has as much less ink, down to a dot.
    let ink = |cell: &Cell| -> f64 {
        page.pixels(cell)
            .as_chunks::<4>()
            .0
            .iter()
            .map(|px| 1.0 - f64::from(px[0]) / 255.0)
            .sum()
    };
    let whole = ink(&cell);
    for up in 1..=8_u32 {
        let less = ink(&cell.above(up)) * 4.0_f64.powi(up as i32);
        let near = if up < 6 { 0.05 } else { 0.25 };
        assert!((less / whole - 1.0).abs() < near, "{up}: {less} of {whole}");
    }
    assert!(ink(&cell.above(12)) < 0.01);
}

/// From further out a line shows what it shows near by, smaller: long
/// curves stay curves, also those of a figure or a wide sweep.
#[test]
fn a_curve_keeps_its_shape_from_further_out() {
    let round = |at: [f64; 2], [wide, high]: [f64; 2], radius: f64| -> Vec<Knot> {
        // Four curves, as few as there can be.
        let [x, y] = at;
        let side = [[1.0, 0.0], [0.0, 1.0], [-1.0, 0.0], [0.0, -1.0], [1.0, 0.0]];
        let corner = [[1.0, 1.0], [-1.0, 1.0], [-1.0, -1.0], [1.0, -1.0]];
        let knot = |[dx, dy]: [f64; 2]| Knot::new([x + dx * wide, y + dy * high], radius);
        let mut knots = vec![knot(side[0])];
        for (by, to) in corner.into_iter().zip(side.into_iter().skip(1)) {
            knots.extend([knot(by), knot(to)]);
        }
        knots
    };
    let sweep = [
        ([60.0, 40.0], 14.0),
        ([64.0, 200.0], 20.0),
        ([200.0, 240.0], 26.0),
        ([420.0, 300.0], 32.0),
        ([250.0, 460.0], 38.0),
    ];
    let drawn: Vec<Knot> = (0..=300)
        .map(|at| f64::from(at) / 300.0)
        .map(|t| Knot::new([40.0 + t * 430.0, 250.0 + 180.0 * (t * 8.0).sin()], 3.0))
        .collect();
    let ways = [
        (
            "sweep",
            sweep.map(|(at, radius)| Knot::new(at, radius)).to_vec(),
        ),
        ("round", round([256.0, 250.0], [220.0, 140.0], 4.0)),
        ("wide", round([256.0, 250.0], [150.0, 170.0], 50.0)),
        ("drawn", fitted(&drawn)),
    ];
    for (name, knots) in ways {
        let mut page = Page::new();
        let home = Cell::new(0, 0, 0);
        page.put(&home, line(BLACK, knots));
        let near = page.pixels(&home);
        for up in 1..=4_u32 {
            let far = page.pixels(&home.above(up));
            shot(&format!("curve-{name}-{up}"), &far);
            let (side, mut worst) = (1_usize << up, 0.0_f64);
            for y in 0..CELL as usize / side {
                for x in 0..CELL as usize / side {
                    let part = (0..side * side).map(|at| {
                        let (dx, dy) = (at % side, at / side);
                        f64::from(near[((y * side + dy + 1) * SIDE + x * side + dx + 1) * 4])
                    });
                    let average = part.sum::<f64>() / (side * side) as f64;
                    let there = f64::from(far[((y + 1) * SIDE + x + 1) * 4]);
                    worst = worst.max((average - there).abs());
                }
            }
            // A line far thinner than a pixel is spread a little wider.
            let most = if name == "drawn" && up == 4 {
                50.0
            } else {
                30.0
            };
            assert!(worst < most, "{name} from {up} levels out: {worst} of 255");
        }
    }
}

/// A click finds the fill it is on, also close to the rim of one that is
/// thousands of screens large.
#[test]
fn a_click_finds_a_fill_just_where_it_shows() {
    let mut page = Page::new();
    let home = Cell::new(0, 0, 0);
    // A hill: one long curve up and one down.
    let ways = [
        [20.0, 480.0],
        [60.0, 90.0],
        [260.0, 80.0],
        [450.0, 70.0],
        [500.0, 480.0],
    ];
    let hill = Line {
        kind: Kind::Shape,
        ..line(BLACK, ways.map(|at| Knot::new(at, 0.0)).to_vec())
    };
    let (rim, order) = (
        super::line::along(&[hill.knots[0], hill.knots[1], hill.knots[2]], 0.37),
        page.put(&home, hill),
    );
    for deep in [0, 3, 7, 12] {
        // The cell so deep the crest goes through.
        let times = 2.0_f64.powi(deep);
        let at = rim.at.map(|v| (v * times / CELL).floor() as i64);
        let cell = home.below(deep as u32).beside(at);
        let pixels = page.pixels(&cell);
        let (mut on, mut off) = (0, 0);
        for y in (4..CELL as usize - 4).step_by(23) {
            for x in (4..CELL as usize - 4).step_by(23) {
                let near = |dx: usize, dy: usize| pixels[((y + dy - 1) * SIDE + x + dx - 1) * 4];
                let around = [near(0, 0), near(4, 0), near(0, 4), near(4, 4), near(2, 2)];
                let there = [x as f64 + 0.5, y as f64 + 0.5];
                let found = page.world.line_at(page.layer, &cell, there, 0.0);
                if around == [0; 5] {
                    assert_eq!(found, Some(order), "{deep} levels in at {there:?}");
                    on += 1;
                } else if around == [255; 5] {
                    assert_eq!(found, None, "{deep} levels in at {there:?}");
                    off += 1;
                }
            }
        }
        assert!(on > 8 && off > 8, "{deep} levels in: {on} on, {off} off");
    }
}

/// How much two tiles beside each other differ where they show the same:
/// the rim of one is the edge of the other.
fn seam(page: &Page, cell: &Cell) -> u8 {
    let here = page.pixels(cell);
    let right = page.pixels(&cell.beside([1, 0]));
    let below = page.pixels(&cell.beside([0, 1]));
    let px = |pixels: &[u8], x: usize, y: usize| pixels[(y * SIDE + x) * 4 + 1];
    let mut worst = 0;
    for at in 1..SIDE - 1 {
        for by in 0..2 {
            worst = worst
                .max(px(&here, SIDE - 2 + by, at).abs_diff(px(&right, by, at)))
                .max(px(&here, at, SIDE - 2 + by).abs_diff(px(&below, at, by)));
        }
    }
    worst
}

#[test]
fn a_rim_stays_in_its_place_however_near_one_looks() {
    // A disc, a bent line and a shape. For each, go in towards a place on
    // its rim, with the disc as far as four hundred levels.
    let disc = || line(BLACK, straight([200.0, 200.0], [200.5, 200.0], 90.0));
    let mut bow = line(
        BLACK,
        fitted(
            &(0..=90)
                .map(|at| {
                    let t = f64::from(at) * 0.02 - 1.0;
                    Knot::new([250.0 + 180.0 * t.cos(), 250.0 + 180.0 * t.sin()], 12.0)
                })
                .collect::<Vec<_>>(),
        ),
    );
    let blob = {
        let path: Vec<[f64; 2]> = (0..200)
            .map(|at| {
                let t = f64::from(at) * std::f64::consts::TAU / 200.0;
                [250.0 + 170.0 * t.cos(), 260.0 + 120.0 * t.sin()]
            })
            .collect();
        let mut shape = line(BLACK, outline(&path));
        shape.kind = Kind::Shape;
        shape
    };
    bow.order = 1;
    for (name, line, deepest) in [("disc", disc(), 400), ("bow", bow, 60), ("blob", blob, 60)] {
        let mut page = Page::new();
        page.put(&Cell::new(0, 0, 0), line);
        // The first pixel of the row that is half ink, one level after
        // the other.
        let mut cell = Cell::new(0, 0, 0);
        let mut pixels = page.pixels(&cell);
        // A row a third of the way down is one two thirds down in the
        // next, and so on, so the walk is never near an edge.
        for level in 1..=deepest {
            let (row, down) = if level % 2 == 1 { (171, 0) } else { (341, 1) };
            // Where the rim crosses it, in units of the cell.
            let gray = |x: usize| f64::from(pixels[((row + 1) * SIDE + x) * 4]) / 255.0;
            let Some(here) = (0..SIDE - 1)
                .find(|x| (gray(*x) > 0.5) != (gray(x + 1) > 0.5))
                .map(|x| x as f64 - 0.5 + (gray(x) - 0.5) / (gray(x) - gray(x + 1)))
            else {
                panic!("{name} is gone at {level}");
            };
            if level <= 30 || level % 20 == 0 {
                let seam = seam(&page, &cell);
                assert!(seam <= 1, "{name} {level}: {seam}");
            }
            if [10, 60, 400].contains(&level) {
                shot(&format!("rim-{name}-{level}"), &pixels);
            }
            // The quarter that has it, and where it should be there.
            let right = here >= CELL * 0.5;
            cell = cell.below(1).beside([i64::from(right), down]);
            let row = if level % 2 == 1 { 341 } else { 171 };
            let there = here * 2.0 - if right { CELL } else { 0.0 };
            pixels = page.pixels(&cell);
            let ink = |x: i64| {
                let x = x.clamp(0, SIDE as i64 - 1) as usize;
                pixels[((row + 1) * SIDE + x) * 4] < 128
            };
            // A pixel here is two there: the rim is within them.
            let x = there.floor() as i64 + 1;
            assert_ne!(ink(x - 5), ink(x + 5), "{name} {level}: {here} {there}");
        }
    }
}

#[test]
fn what_is_drawn_deep_in_lies_exactly_on_what_it_was_drawn_on() {
    for depth in [10_u32, 19, 20, 21, 60, 400] {
        let mut page = Page::new();
        let top = Cell::new(3, -5, 2);
        page.put(
            &top,
            line(BLACK, straight([-300.0, 171.0], [900.0, 171.0], 60.0)),
        );
        // The rim lies at 111 and 231 units down, which is a whole number
        // of cells further in: the cell that has it as its first row.
        let mut cell = top.beside([0, 0]);
        let mut row = 111.0;
        for _ in 0..depth {
            cell = cell.below(1).beside([1, 0]);
            row *= 2.0;
            let down = (row / CELL).floor();
            cell = cell.beside([0, down as i64]);
            row -= down * CELL;
        }
        assert!((0.0..CELL).contains(&row));
        let row = row as usize;
        if row > 0 {
            assert_eq!(page.gray(&cell, [100, row - 1]), 255, "{depth}");
        }
        assert_eq!(page.gray(&cell, [100, row]), 0, "{depth}");
        // A line drawn here along the rim, half on the ink.
        let at = row as f64;
        page.put(&cell, line(RED, straight([10.0, at], [500.0, at], 8.0)));
        let pixels = page.pixels(&cell);
        let px = |y: usize| {
            let at = ((y + 1) * SIDE + 101) * 4;
            [pixels[at], pixels[at + 1]]
        };
        for y in 0..512_usize {
            let want = if (y as f64 + 0.5 - at).abs() < 8.0 {
                [255, 0]
            } else if y < row {
                [255, 255]
            } else {
                [0, 0]
            };
            assert_eq!(px(y), want, "{depth} {y}");
        }
        // Out again both are there, and undone they are not.
        assert_eq!(page.gray(&top, [100, 171]), 0);
        for edit in page.done.iter_mut().rev() {
            edit.revert(&mut page.arena).unwrap();
        }
        page.follow();
        assert_eq!(page.gray(&top, [100, 171]), 255);
        assert_eq!(page.gray(&cell, [100, row]), 255);
    }
}

#[test]
fn no_seams_between_tiles_at_any_level() {
    let mut page = Page::new();
    let top = Cell::new(0, 0, 0);
    let mut chance = 7_u64;
    let mut next = || {
        chance = chance
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        (chance >> 40) as f64 / f64::from(1 << 24)
    };
    for at in 0..60 {
        let path: Vec<Knot> = {
            let (x, y) = (next() * 900.0 - 100.0, next() * 900.0 - 100.0);
            let (a, b, r) = (next() * 7.0, next() * 260.0, 0.3 + next() * 20.0);
            (0..80)
                .map(|step| {
                    let t = f64::from(step) / 80.0;
                    Knot::new(
                        [x + b * (t * a).cos(), y + b * (t * a).sin()],
                        r * (1.0 - t * 0.8),
                    )
                })
                .collect()
        };
        let mut one = line([next() as f32, next() as f32, next() as f32], fitted(&path));
        one.opacity = 0.4 + 0.6 * next() as f32;
        if at % 5 == 0 {
            one.hardness = 0.3;
        }
        if at % 7 == 0 {
            one.kind = Kind::Erase;
        }
        let cell = if at % 3 == 0 {
            top.below(3).beside([4, 4])
        } else {
            top.clone()
        };
        page.put(&cell, one);
    }
    shot("seams", &page.pixels(&top));
    shot("seams-in", &page.pixels(&top.below(3).beside([4, 4])));
    for cell in [
        top.above(3),
        top.above(1),
        top.clone(),
        top.below(1),
        top.below(3).beside([4, 4]),
        top.below(6).beside([33, 40]),
        top.below(14).beside([9000, 8000]),
        top.below(24).beside([9_000_000, 8_000_000]),
    ] {
        assert!(seam(&page, &cell) <= 2, "{cell:?}");
    }
}

#[test]
fn later_lines_lie_on_top_whatever_their_level() {
    let mut page = Page::new();
    let top = Cell::new(0, 0, 0);
    let deep = top.below(3).beside([4, 4]);
    // Far in first, then over it from further out, then far in again.
    page.put(
        &deep,
        line(RED, straight([256.0, 256.0], [256.0, 300.0], 200.0)),
    );
    let px = |page: &Page, cell: &Cell, [x, y]: [usize; 2]| {
        let at = ((y + 1) * SIDE + x + 1) * 4;
        <[u8; 3]>::try_from(&page.pixels(cell)[at..at + 3]).unwrap()
    };
    let middle = [288, 288];
    assert_eq!(px(&page, &top, middle), [255, 0, 0]);
    page.put(
        &top,
        line(BLACK, straight([200.0, 288.0], [400.0, 288.0], 40.0)),
    );
    assert_eq!(px(&page, &top, middle), [0, 0, 0]);
    assert_eq!(px(&page, &deep, [256, 256]), [0, 0, 0]);
    // An eraser line far in takes both away under it, and only there.
    let mut rubber = line(BLACK, straight([256.0, 256.0], [260.0, 256.0], 60.0));
    rubber.kind = Kind::Erase;
    page.put(&deep, rubber);
    assert_eq!(px(&page, &deep, [256, 256]), [255, 255, 255]);
    assert_eq!(px(&page, &deep, [256, 400]), [0, 0, 0]);
    assert_eq!(px(&page, &top, middle), [255, 255, 255]);
    // And what comes after the eraser is there again, a hundred levels
    // in too.
    let further = deep.below(100).beside([1, 1]);
    let further = Cell {
        x: deep.x.doubled(100).plus(3),
        y: deep.y.doubled(100).plus(3),
        ..further
    };
    let inside = Cell {
        x: further.x.plus(0),
        ..further
    };
    page.put(
        &inside,
        line(RED, straight([20.0, 20.0], [480.0, 20.0], 10.0)),
    );
    assert_eq!(px(&page, &inside, [100, 20]), [255, 0, 0]);
    assert_eq!(px(&page, &inside, [100, 200]), [0, 0, 0]);
}

#[test]
fn layers_hide_fade_and_lie_in_their_order() {
    let mut page = Page::new();
    let cell = Cell::new(0, 0, 0);
    page.put(
        &cell,
        line(BLACK, straight([50.0, 100.0], [450.0, 100.0], 30.0)),
    );
    let (mut add, over) = super::super::doc::add_raster_layer(
        &page.arena,
        page.picture,
        Some(page.layer),
        "Over".into(),
        None,
    )
    .unwrap();
    add.apply(&mut page.arena).unwrap();
    page.follow();
    let under = std::mem::replace(&mut page.layer, over);
    page.put(
        &cell,
        line(RED, straight([200.0, 50.0], [200.0, 400.0], 20.0)),
    );
    let px = |page: &Page, at: [usize; 2]| {
        let at = ((at[1] + 1) * SIDE + at[0] + 1) * 4;
        <[u8; 3]>::try_from(&page.pixels(&cell)[at..at + 3]).unwrap()
    };
    assert_eq!(px(&page, [200, 100]), [255, 0, 0]);
    let set = |page: &mut Page, id, key: &str, value: sue_core::Value| {
        page.arena
            .get_by_id_mut(id)
            .unwrap()
            .properties_mut()
            .set(key.to_owned(), value);
        page.follow();
    };
    set(&mut page, over, picture::OPACITY, 0.5.into());
    assert_eq!(px(&page, [200, 100]), [128, 0, 0]);
    assert_eq!(px(&page, [200, 300]), [255, 128, 128]);
    // Kept to what is below it.
    set(&mut page, over, picture::CLIP, true.into());
    assert_eq!(px(&page, [200, 100]), [128, 0, 0]);
    assert_eq!(px(&page, [200, 300]), [255, 255, 255]);
    set(&mut page, over, picture::CLIP, false.into());
    set(&mut page, under, picture::VISIBLE, false.into());
    assert_eq!(px(&page, [200, 100]), [255, 128, 128]);
    // Whichever layer is drawn on, a tile looks the same.
    set(&mut page, under, picture::VISIBLE, true.into());
    set(&mut page, over, picture::BLEND, "multiply".into());
    let one = tile::paint(&page.world, &cell, Some(over)).pixels(WHOLE);
    for layer in [Some(under), None] {
        let other = tile::paint(&page.world, &cell, layer).pixels(WHOLE);
        let worst = one.iter().zip(&other).map(|(a, b)| a.abs_diff(*b)).max();
        assert!(worst <= Some(1), "{worst:?}");
    }
    // Deleted with its lines, copied with its lines.
    let (mut copy, copies) =
        super::super::doc::duplicate_layers(&page.arena, page.picture, &[over]).unwrap();
    copy.apply(&mut page.arena).unwrap();
    assert_eq!(store::cells(&page.arena, copies[0]).len(), 1);
    let mut gone = super::super::doc::delete_layers(&page.arena, page.picture, &[over]).unwrap();
    let cells = store::cells(&page.arena, over);
    gone.apply(&mut page.arena).unwrap();
    assert!(page.arena.get_by_id(cells[0]).is_err());
    gone.revert(&mut page.arena).unwrap();
    assert_eq!(store::cells(&page.arena, over), cells);
}

#[test]
fn a_line_being_drawn_looks_as_it_will_look_when_kept() {
    let mut page = Page::new();
    let cell = Cell::new(0, 0, 0);
    page.put(
        &cell,
        line(RED, straight([20.0, 20.0], [480.0, 440.0], 30.0)),
    );
    for (kind, hardness) in [(Kind::Ink, 1.0), (Kind::Erase, 1.0), (Kind::Ink, 0.2)] {
        let way: Vec<Knot> = (0..=240)
            .map(|at| {
                let t = f64::from(at) / 240.0;
                Knot::new(
                    [40.0 + 700.0 * t, 250.0 + 150.0 * (t * 8.0).sin()],
                    6.0 + 9.0 * t,
                )
            })
            .collect();
        let mut look = line(BLACK, Vec::new());
        (look.kind, look.hardness, look.opacity) = (kind, hardness, 0.8);
        // Shown on the tiles one level further in, a bit at a time.
        let on: HashSet<Cell> = (0..3)
            .flat_map(|x| (0..2).map(move |y| [x, y]))
            .map(|by| cell.below(1).beside(by))
            .collect();
        let mut live = Live::new(page.layer, look.clone(), cell.clone(), 1);
        let mut shown: std::collections::HashMap<Cell, Vec<u8>> = on
            .iter()
            .map(|cell| (cell.clone(), page.pixels(cell)))
            .collect();
        let tiles: std::collections::HashMap<Cell, tile::Tile> = on
            .iter()
            .map(|cell| {
                (
                    cell.clone(),
                    tile::paint(&page.world, cell, Some(page.layer)),
                )
            })
            .collect();
        let mut show = |live: &mut Live| {
            for (cell, marks) in live.changed() {
                let whole = shown.get_mut(&cell).unwrap();
                live::show(tiles.get(&cell), &[&*live], &cell, &marks, whole);
            }
        };
        for step in 0..12 {
            let (from, to) = (step * 20, (step + 1) * 20);
            let tail = &way[to..(to + 15).min(way.len())];
            live.lay(&way[from..to], tail, &on);
            show(&mut live);
        }
        live.lay(&way[240..], &[], &on);
        show(&mut live);
        look.knots = fitted(&way);
        page.put(&cell, look);
        for at in &on {
            let kept = page.pixels(at);
            let mut whole = tiles[at].pixels(WHOLE);
            if let Some(marks) = live.on(at) {
                live::show(Some(&tiles[at]), &[&live], at, &marks, &mut whole);
            }
            for other in [&shown[at], &whole] {
                let worst = kept
                    .iter()
                    .zip(other.iter())
                    .map(|(a, b)| a.abs_diff(*b))
                    .max();
                assert!(worst < Some(64), "{kind:?} {hardness} {worst:?}");
                let sum: u64 = kept
                    .iter()
                    .zip(other.iter())
                    .map(|(a, b)| u64::from(a.abs_diff(*b)))
                    .sum();
                assert!(sum < 60_000, "{kind:?} {hardness} {sum}");
            }
        }
    }
    // Where there is no tile yet it shows on its own.
    let mut live = Live::new(page.layer, line(RED, Vec::new()), cell.clone(), 0);
    let on = HashSet::from([cell.clone()]);
    live.lay(&[Knot::new([100.0, 100.0], 20.0)], &[], &on);
    let changed = live.changed();
    assert_eq!(live.on(&cell).as_ref(), Some(&changed[0].1));
    let mut whole = vec![0; SIDE * SIDE * 4];
    live::show(None, &[&live], &cell, &changed[0].1, &mut whole);
    let px = |x: usize, y: usize| whole[(y * SIDE + x) * 4..][..4].to_vec();
    assert_eq!(
        (px(100, 100), px(130, 100)),
        (vec![255, 0, 0, 255], vec![0; 4])
    );
    // Once told, it is not told again.
    live.lay(&[], &[], &on);
    assert!(live.changed().is_empty());
}

#[test]
fn the_parts_of_a_stroke_look_like_one_line() {
    // A loop that crosses itself, getting wider, over something else.
    let cell = Cell::new(0, 0, 0);
    let way: Vec<Knot> = (0..=300)
        .map(|at| {
            let t = f64::from(at) / 300.0;
            let turn = t * 9.0;
            Knot::new(
                [
                    260.0 + (40.0 + 170.0 * t) * turn.cos(),
                    250.0 + (190.0 - 120.0 * t) * turn.sin(),
                ],
                4.0 + 22.0 * t,
            )
        })
        .collect();
    let under = line(RED, straight([20.0, 30.0], [490.0, 470.0], 60.0));
    for (kind, hardness, opacity) in [
        (Kind::Ink, 1.0, 0.4),
        (Kind::Ink, 0.1, 1.0),
        (Kind::Erase, 0.3, 0.6),
        (Kind::Ink, 1.0, 1.0),
    ] {
        let mut look = line(BLACK, Vec::new());
        (look.kind, look.hardness, look.opacity) = (kind, hardness, opacity);
        let (mut one, mut many) = (Page::new(), Page::new());
        one.put(&cell, under.clone());
        many.put(&cell, under.clone());
        one.put(
            &cell,
            Line {
                knots: fitted(&way),
                ..look.clone()
            },
        );
        // The same in three parts, each kept at another level and meeting
        // the one before it, drawn over what is there of them.
        let mut before = Under::default();
        let mut parts = HashSet::new();
        let on = HashSet::from([cell.clone()]);
        for (part, (from, to, level)) in [(0, 110, 1), (110, 180, -1), (180, 300, 3)]
            .into_iter()
            .enumerate()
        {
            let home = cell.at_level(level);
            let map = cell.map(&home).unwrap();
            let knots: Vec<Knot> = way[from..=to]
                .iter()
                .map(|knot| knot.mapped(&map))
                .collect();
            let kept = Line {
                part: part as u32 + 1,
                knots: fitted(&knots),
                ..look.clone()
            };
            let tile = tile::paint(&many.world, &cell, Some(many.layer));
            let mut live =
                Live::new(many.layer, look.clone(), cell.clone(), 0).after(before.clone());
            live.lay(&way[from..=to], &[], &on);
            let mut wet = tile.pixels(WHOLE);
            for (_, marks) in live.changed() {
                live::show(Some(&tile), &[&live], &cell, &marks, &mut wet);
            }
            before.add(&live);
            let order = many.put(&home, kept);
            parts.insert(order);
            // A tile painted with it on says the same.
            let shown = Shown::of(&many.world, &cell);
            let stroke = parts.iter().min().map(|first| first - 1);
            let tile = shown.paint(Some(many.layer), stroke, &|| false).unwrap();
            let [told, known] = [tile.stroke, before.on(&cell)].map(Option::unwrap);
            let off = told.px.iter().zip(&known.px).map(|(a, b)| (a - b).abs());
            let off = off.fold(0.0, f32::max);
            assert!(off < 0.2, "{kind:?} {hardness} {opacity} {off}");
            let dry = many.pixels(&cell);
            let worst = wet.iter().zip(&dry).map(|(a, b)| a.abs_diff(*b)).max();
            assert!(worst < Some(40), "{kind:?} {hardness} {opacity} {worst:?}");
        }
        for at in [cell.clone(), cell.below(2).beside([2, 1]), cell.above(2)] {
            // Each may be 0.06 units from what was drawn.
            let most = if at.level > 0 { 125 } else { 64 };
            let (one, many) = (one.pixels(&at), many.pixels(&at));
            let off = one.iter().zip(&many).map(|(a, b)| a.abs_diff(*b));
            let worst = off.clone().max();
            let sum: u64 = off.map(u64::from).sum();
            assert!(
                worst < Some(5) || worst < Some(most) && sum < 100_000,
                "{kind:?} {hardness} {opacity} at {at:?}: {worst:?} {sum}"
            );
        }
        // Whoever takes up one part has all of it, and nothing else.
        let mut some = HashSet::from([*parts.iter().next().unwrap()]);
        many.world.whole_strokes(many.layer, &mut some);
        assert_eq!(some, parts);
        let mut none = HashSet::from([1]);
        many.world.whole_strokes(many.layer, &mut none);
        assert_eq!(none, HashSet::from([1]));
    }
}

#[test]
fn a_tip_touches_the_lines_it_passes_over_at_any_level() {
    let mut page = Page::new();
    let top = Cell::new(0, 0, 0);
    page.put(
        &top,
        line(BLACK, straight([-700.0, 100.0], [700.0, 100.0], 4.0)),
    );
    let mut square = line(
        BLACK,
        corners(
            &[
                [300.0, 300.0],
                [400.0, 300.0],
                [400.0, 400.0],
                [300.0, 400.0],
                [300.0, 300.0],
            ]
            .map(|at| Knot::new(at, 0.0)),
        ),
    );
    square.kind = Kind::Shape;
    page.put(&top, square);
    let touched = |cell: &Cell, way: [[f64; 2]; 2], radius: f64| {
        page.world.touched(page.layer, cell, way, radius).len()
    };
    // Across the line, beside it, just near enough.
    assert_eq!(touched(&top, [[50.0, 50.0], [50.0, 150.0]], 1.0), 1);
    assert_eq!(touched(&top, [[50.0, 50.0], [60.0, 90.0]], 5.0), 0);
    assert_eq!(touched(&top, [[50.0, 50.0], [60.0, 90.0]], 6.5), 1);
    // Far to the left, where only the line itself goes.
    assert_eq!(touched(&top, [[-650.0, 99.0], [-650.0, 99.0]], 1.0), 1);
    // Inside the square and through both.
    assert_eq!(touched(&top, [[350.0, 350.0], [351.0, 350.0]], 1.0), 1);
    assert_eq!(touched(&top, [[350.0, 50.0], [350.0, 350.0]], 1.0), 2);
    // The rim of the line sixteen levels further in: 104 units down.
    let near = top.below(16);
    let rim = 104.0 * 65536.0;
    let cell = near.beside([0, (rim / CELL) as i64]);
    assert_eq!(touched(&cell, [[20.0, 9.0], [90.0, 9.0]], 5.0), 0);
    assert_eq!(touched(&cell, [[20.0, 3.0], [90.0, 9.0]], 5.0), 1);
    // And from far out all of it is a speck.
    let far = top.above(6);
    assert_eq!(touched(&far, [[0.0, 0.0], [6.0, 6.0]], 3.0), 2);
}

#[test]
fn the_box_around_a_world_holds_all_its_levels() {
    let mut page = Page::new();
    assert!(page.world.extent().is_none());
    let top = Cell::new(0, 0, 0);
    page.put(
        &top,
        line(BLACK, straight([100.0, 100.0], [300.0, 100.0], 4.0)),
    );
    let near = |extent: &super::Extent, rect: [f64; 4]| {
        extent
            .rect
            .iter()
            .zip(rect)
            .all(|(a, b)| (a - b).abs() < 1e-6 * b.abs().max(1.0))
    };
    let deep = Cell {
        level: 300,
        x: top.x.doubled(300).plus(7),
        y: Whole::from(1).doubled(300),
    };
    page.put(
        &deep,
        line(BLACK, straight([5.0, 5.0], [300.0, 100.0], 4.0)),
    );
    let all = page.world.extent().unwrap();
    assert_eq!(all.cell, top);
    assert!(near(&all, [0.0, 96.0, 304.0, 512.0]), "{all:?}");
    let settled = all.settled(1000.0).unwrap();
    assert_eq!(settled.cell.level, 1);
    // Only the one deep in: its own box, however deep.
    page.done[0].revert(&mut page.arena).unwrap();
    page.follow();
    let one = page.world.extent().unwrap().settled(1000.0).unwrap();
    assert_eq!(one.cell.level, 301);
    let far: Vec<Arc<Line>> = page
        .world
        .shown()
        .map(|(_, line)| Arc::clone(line))
        .collect();
    assert_eq!(far.len(), 1);
}

/// What it costs to read, add to and paint a world of 100,000 lines.
#[test]
#[ignore = "a measurement; run it alone, optimized"]
fn world_cost() {
    let mut chance = 5_u64;
    let mut next = || {
        chance = chance
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        (chance >> 40) as f64 / f64::from(1 << 24)
    };
    let mut page = Page::new();
    let mut lines: std::collections::HashMap<Cell, Vec<Line>> = std::collections::HashMap::new();
    for order in 0..100_000_i64 {
        // Forty levels, each further in at one of a few places, some of
        // them full of lines.
        let level = (next() * 40.0) as u32;
        let mut cell = Cell::new(0, 0, 0);
        for step in 0..level {
            let by = [i64::from(step % 2 == 0), i64::from(step % 3 == 0)];
            cell = cell.below(1).beside(by);
        }
        let cell = cell.beside([(next() * 4.0) as i64 - 1, (next() * 4.0) as i64 - 1]);
        let (x, y, long) = (next() * CELL, next() * CELL, 10.0 + next() * 200.0);
        let (turn, bow) = (next() * 6.3, next() * 3.0 - 1.5);
        let path: Vec<Knot> = (0..24)
            .map(|at| {
                let t = f64::from(at) / 23.0;
                let way = turn + bow * t;
                Knot::new(
                    [x + long * t * way.cos(), y + long * t * way.sin()],
                    1.0 + 3.0 * t,
                )
            })
            .collect();
        let mut one = line([next() as f32, next() as f32, 0.5], fitted(&path));
        one.order = order;
        let (cell, one) = store::settled(&cell, one);
        lines.entry(cell).or_default().push(one);
    }
    let started = sue_core::clock::Instant::now();
    for (cell, lines) in &lines {
        let (mut edit, _) = store::add(
            super::super::doc::Edit::new("Lines"),
            page.layer,
            None,
            cell,
            lines,
        );
        edit.apply(&mut page.arena).unwrap();
    }
    println!("put {} cells: {:?}", lines.len(), started.elapsed());
    let started = sue_core::clock::Instant::now();
    page.follow();
    println!("read {} lines: {:?}", page.world.lines(), started.elapsed());
    let started = sue_core::clock::Instant::now();
    page.put(
        &Cell::new(0, 0, 0),
        line(BLACK, straight([1.0, 1.0], [90.0, 90.0], 3.0)),
    );
    println!("one more line: {:?}", started.elapsed());
    let started = sue_core::clock::Instant::now();
    let _ = page.world.extent();
    println!("box around all: {:?}", started.elapsed());
    let mut cell = Cell::new(0, 0, 0).above(4);
    for step in 0..44_u32 {
        let started = sue_core::clock::Instant::now();
        let shown = tile::Shown::of(&page.world, &cell);
        let found = started.elapsed();
        let items = shown.items();
        let tile = shown.paint(Some(page.layer), None, &|| false).unwrap();
        println!(
            "level {}: {items} lines, found {found:?}, all {:?}, {} KB",
            cell.level,
            started.elapsed(),
            tile.bytes() / 1024
        );
        let by = if step < 4 {
            [0, 0]
        } else {
            [
                i64::from((step - 4) % 2 == 0),
                i64::from((step - 4) % 3 == 0),
            ]
        };
        cell = cell.below(1).beside(by);
    }
}

/// A line that passes by a tile without a mark on it leaves nothing to
/// show again there.
/// A line is looked for in the cells it is on: along a long one not in
/// all of the box around it, and not without end whatever its width says.
#[test]
fn a_line_is_in_the_cells_it_is_on() {
    use super::index::reached;
    let far = 900_000.0;
    let long = line(BLACK, straight([10.0, 10.0], [far, far * 0.5], 3.0));
    let cells = reached(&long);
    for step in 0..=10_000 {
        let t = f64::from(step) / 10_000.0;
        let at = [10.0 + (far - 10.0) * t, 10.0 + (far * 0.5 - 10.0) * t];
        for side in [-3.0, 3.0] {
            let cell = [at[0], at[1] + side].map(|v| (v / super::CELL).floor() as i64);
            assert!(cells.contains(&cell), "{at:?}");
        }
    }
    let most = (far / super::CELL) as usize * 4;
    assert!(cells.len() < most, "{} cells", cells.len());

    let wide = line(BLACK, straight([0.0, 0.0], [100.0, 0.0], 1e9));
    let cells = reached(&wide);
    assert!(cells.contains(&[0, 0]) && cells.contains(&[400, -400]));
    assert!(cells.len() < 1 << 21);
}

#[test]
fn a_line_that_only_passes_by_a_tile_leaves_it_alone() {
    let page = Page::new();
    let cell = Cell::new(0, 0, 0);
    let on: std::collections::HashSet<Cell> =
        [cell.clone(), cell.beside([1, 0])].into_iter().collect();
    let look = line(BLACK, straight([0.0, 0.0], [1.0, 0.0], 1.0));
    let mut live = Live::new(page.layer, look, cell.clone(), 0);
    // It ends just before the pixels of the tile to the right begin.
    let way = straight([CELL - 3.6, 100.0], [CELL - 3.6, 300.0], 2.0);
    for (more, tail) in [(&way[..1], &way[..]), (&way[1..], &way[..0]), (&[], &[])] {
        live.lay(more, tail, &on);
        for (at, marks) in live.changed() {
            assert!(marks.around().is_some(), "{at:?}");
            assert_eq!(at, cell, "only where it is");
        }
    }
    assert!(live.on(&cell.beside([1, 0])).is_none());
}

/// A movie's pictures are what each of them is alone, though they keep
/// tiles from one to the next, and move by less than a pixel at a time.
#[test]
fn pictures_that_follow_each_other_are_right_on_their_own() {
    use super::view::{Frame, Reel};
    let mut page = Page::new();
    let home = Cell::new(0, 0, 0);
    let deep = home.below(3).beside([4, 4]);
    let ways = [[60.0, 80.0], [440.0, 420.0], [6.0, 9.0]];
    page.put(&home, line([0.0; 3], straight(ways[0], ways[1], 14.0)));
    page.put(
        &deep,
        line([0.8, 0.2, 0.1], straight(ways[1], ways[2], 9.0)),
    );
    let frame = |step: u32| {
        let unit = 0.5_f64.powf(f64::from(step) / 7.0);
        let (sin, cos) = (f64::from(step) * 0.02).sin_cos();
        Frame {
            size: [240, 160],
            cell: home.clone(),
            corner: [256.0 - 120.0 * unit, 256.0 - 80.0 * unit],
            right: [cos * unit, sin * unit],
            down: [-sin * unit, cos * unit],
        }
    };
    let go_on = || false;
    let mut reel = Reel::default();
    let mut before: Option<Vec<u8>> = None;
    for step in 0..24 {
        let next = reel.paint(&frame(step), &page.world, &go_on).unwrap();
        let alone = Reel::default().paint(&frame(step), &page.world, &go_on);
        let next = next.bytes().unwrap().to_vec();
        assert!(next == alone.unwrap().bytes().unwrap(), "picture {step}");
        assert!(before.as_ref() != Some(&next), "picture {step} moved on");
        before = Some(next);
    }
    // It is the picture an export of the view makes.
    let turned = frame(5);
    let other = turned.paint(&page.world, true, &|_| false).unwrap();
    let again = reel.paint(&turned, &page.world, &go_on).unwrap();
    assert!(other.bytes().unwrap() == again.bytes().unwrap());
    // One that nobody waits for is not made.
    assert!(
        Reel::default()
            .paint(&frame(0), &page.world, &|| true)
            .is_none()
    );
}

/// Whatever a world is made of, a tile shows what the four tiles under it
/// show, half as large.
#[test]
fn a_tile_looks_like_the_four_under_it() {
    // A die of its own, the same each time.
    let mut state = 0x9e37_79b9_7f4a_7c15_u64;
    let mut die = move || {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        (state >> 11) as f64 / (1_u64 << 53) as f64
    };
    let mut most = (0, 0.0_f64);
    for world in 0..24 {
        let mut page = Page::new();
        let home = Cell::new(0, 0, 0);
        let mut told = Vec::new();
        for _ in 0..6 {
            let deep = (die() * 5.0) as u32;
            let times = 2.0_f64.powi(deep as i32);
            let at = [die(), die()].map(|v| (v * times) as i64);
            let kind = match (die() * 5.0) as u32 {
                0 => Kind::Shape,
                1 => Kind::Erase,
                _ => Kind::Ink,
            };
            let wide = 1.0 + die() * die() * 60.0;
            let knots = (0..5)
                .map(|_| Knot::new([die() * CELL, die() * CELL], wide * (0.5 + die())))
                .collect();
            let mut line = Line {
                kind,
                opacity: if die() < 0.5 {
                    1.0
                } else {
                    0.3 + die() as f32 * 0.6
                },
                hardness: if die() < 0.5 { 1.0 } else { die() as f32 },
                ..line([die(), die(), die()].map(|v| v as f32), knots)
            };
            if kind.is_filled() {
                line.close();
            }
            told.push(format!(
                "{deep} {kind:?} r {wide:.0} o {:.1} h {:.1}",
                line.opacity, line.hardness
            ));
            page.put(&home.below(deep).beside(at), line);
        }
        for cell in [
            home.above(1),
            home.clone(),
            home.below(1),
            home.below(2).beside([1, 2]),
        ] {
            let whole = tile::paint(&page.world, &cell, None).pixels(WHOLE);
            let four = halved(&page, &cell);
            let (mut apart, mut sum) = (0, 0.0);
            for y in 1..=CELL as usize {
                for x in 1..=CELL as usize {
                    let at = (y * SIDE + x) * 4;
                    let far = (at..at + 3).map(|at| whole[at].abs_diff(four[at]));
                    let far = far.max().unwrap_or(0);
                    // One pixel here and there, at a tip or where two
                    // rims meet in it.
                    apart += usize::from(far > 48);
                    sum += f64::from(far);
                }
            }
            let mean = sum / (CELL * CELL);
            if apart > 24 || mean > 0.5 {
                shot("four-one", &whole);
                shot("four-under", &four);
                panic!(
                    "world {world}, level {}: {apart} pixels, {mean:.3} on average: {told:?}",
                    cell.level
                );
            }
            most = (most.0.max(apart), most.1.max(mean));
        }
    }
    println!("{most:?}");
}

/// `cell` as the four tiles under it show it, half as large (its rim is
/// left white).
fn halved(page: &Page, cell: &Cell) -> Vec<u8> {
    let half = CELL as usize / 2;
    let mut out = vec![255; SIDE * SIDE * 4];
    for [right, down] in [[0, 0], [1, 0], [0, 1], [1, 1]] {
        let under = cell.below(1).beside([right as i64, down as i64]);
        let under = tile::paint(&page.world, &under, None).pixels(WHOLE);
        for y in 0..half {
            for x in 0..half {
                let to = ((down * half + y + 1) * SIDE + right * half + x + 1) * 4;
                for channel in 0..3 {
                    let four = [[1, 1], [2, 1], [1, 2], [2, 2]].map(|[dx, dy]| {
                        u32::from(under[((y * 2 + dy) * SIDE + x * 2 + dx) * 4 + channel])
                    });
                    out[to + channel] = ((four.iter().sum::<u32>() + 2) / 4) as u8;
                }
            }
        }
    }
    out
}
