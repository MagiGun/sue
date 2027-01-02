//! Lines that became pixels beside the same lines.

use std::collections::HashSet;

use sue_core::{ReversibleTransaction, SueFile};

use super::super::cell::Cell;
use super::super::index::Change;
use super::super::line::{Kind, Knot, Line};
use super::super::tests::{BLACK, Page, line, soft_line, straight};
use super::super::tile::SIDE;
use super::super::{CELL, World, corners};

const RED: [f32; 3] = [0.9, 0.1, 0.2];
const BLUE: [f32; 3] = [0.1, 0.3, 0.9];

/// The same lines on two canvases: as lines, and as pixels.
struct Both {
    lines: Page,
    pixels: Page,
}

impl Both {
    fn new() -> Self {
        Self {
            lines: Page::new(),
            pixels: Page::new(),
        }
    }

    fn put(&mut self, cell: &Cell, line: Line) {
        self.lines.put(cell, line.clone());
        self.pixels.paint(cell, line);
    }

    /// How far the two are from each other in `cell`: on average, and at
    /// most, out of 255.
    fn apart(&self, cell: &Cell) -> (f64, u8) {
        apart(&self.lines.pixels(cell), &self.pixels.pixels(cell))
    }
}

fn apart(a: &[u8], b: &[u8]) -> (f64, u8) {
    let (mut sum, mut most) = (0, 0);
    for (a, b) in a.iter().zip(b) {
        let far = a.abs_diff(*b);
        sum += u64::from(far);
        most = far.max(most);
    }
    (sum as f64 / a.len() as f64, most)
}

/// A square of full ink, `side` units wide.
fn square([x, y]: [f64; 2], side: f64, color: [f32; 3]) -> Line {
    let all = [
        [x, y],
        [x + side, y],
        [x + side, y + side],
        [x, y + side],
        [x, y],
    ];
    Line {
        kind: Kind::Shape,
        ..line(color, corners(&all.map(|at| Knot::new(at, 0.0))))
    }
}

fn erased(line: Line) -> Line {
    Line {
        kind: if line.kind.is_filled() {
            Kind::Hole
        } else {
            Kind::Erase
        },
        ..line
    }
}

/// Numbers that look like chance and are the same every time.
struct Dice(u64);

impl Dice {
    fn next(&mut self, below: u64) -> u64 {
        self.0 = self
            .0
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        (self.0 >> 33) % below
    }

    fn part(&mut self) -> f64 {
        self.next(10_000) as f64 / 10_000.0
    }
}

#[test]
fn a_line_looks_as_it_did_once_it_is_pixels() {
    let home = Cell::new(3, -2, 5);
    let mut both = Both::new();
    both.put(
        &home,
        line(RED, straight([40.0, 60.0], [900.0, 300.0], 30.0)),
    );
    both.put(
        &home,
        Line {
            knots: straight([100.0, 500.0], [480.0, 20.0], 60.0),
            opacity: 0.6,
            ..soft_line()
        },
    );
    both.put(
        &home,
        erased(Line {
            opacity: 0.5,
            ..line(BLACK, straight([0.0, 200.0], [700.0, 260.0], 12.0))
        }),
    );
    both.put(&home, square([300.0, 300.0], 90.0, BLUE));
    for by in [[0, 0], [1, 0], [0, 1], [-1, 0]] {
        let (_, most) = both.apart(&home.beside(by));
        assert!(most <= 3, "{by:?}: {most}");
    }
    // A cell has one pane, whatever number of lines went into it.
    let layer = both.pixels.world.layer(both.pixels.layer).unwrap();
    assert_eq!(layer.panes(&home).len(), 1);
    // From further out the two are made smaller in their own ways.
    for up in 1..=6 {
        let (mean, _) = both.apart(&home.above(up));
        assert!(mean < 0.6, "{up}: {mean}");
    }
}

#[test]
fn later_paint_covers_finer_and_coarser_paint() {
    let home = Cell::new(0, 0, 0);
    let fine = home.below(4).beside([6, 7]);
    let mut both = Both::new();
    both.put(&home, square([0.0, 0.0], 400.0, RED));
    // Small things on it.
    both.put(&fine, square([50.0, 50.0], 300.0, BLUE));
    let near = both.pixels.pixels(&fine);
    assert!(both.apart(&fine).1 <= 3);
    // Half of them rubbed out from far out, with what they lie on, and
    // painted over a little.
    both.put(
        &home,
        erased(Line {
            opacity: 0.5,
            ..line(BLACK, straight([180.0, 220.0], [240.0, 220.0], 40.0))
        }),
    );
    assert_ne!(both.pixels.pixels(&fine), near);
    for cell in [&home, &fine] {
        let (mean, most) = both.apart(cell);
        // Pixels are rounded each time something is painted on them.
        assert!(mean < 0.8 && (cell != &fine || most <= 3), "{mean} {most}");
    }
    both.put(
        &home,
        Line {
            opacity: 0.3,
            ..line(BLACK, straight([100.0, 222.0], [300.0, 222.0], 30.0))
        },
    );
    // And once more something small on all of it.
    both.put(
        &fine,
        line(RED, straight([10.0, 10.0], [500.0, 490.0], 9.0)),
    );
    for cell in [&home, &fine, &home.above(2), &home.below(2).beside([1, 1])] {
        let (mean, _) = both.apart(cell);
        assert!(mean < 0.9, "{cell:?}: {mean}");
    }
}

#[test]
fn an_eraser_leaves_nothing_behind() {
    let home = Cell::default();
    let mut page = Page::new();
    let paper = page.pixels(&home);
    page.paint(&home, square([10.0, 10.0], 700.0, RED));
    page.paint(&home.below(3), square([100.0, 100.0], 300.0, BLUE));
    page.paint(&home, erased(square([-20.0, -20.0], 900.0, RED)));
    for cell in [home.clone(), home.below(3), home.above(3)] {
        assert_eq!(page.pixels(&cell), paper);
    }
    // On an empty layer there is nothing to keep of it.
    let mut page = Page::new();
    page.paint(&home, erased(square([0.0, 0.0], 300.0, RED)));
    assert!(super::super::store::cells(&page.arena, page.layer).is_empty());
    // What was painted and is all gone takes no room.
    page.paint(&home, square([10.0, 10.0], 100.0, RED));
    page.paint(&home, erased(square([0.0, 0.0], 300.0, RED)));
    assert!(super::super::store::cells(&page.arena, page.layer).is_empty());
}

#[test]
fn pixels_come_back_with_undo_and_from_a_file() {
    let home = Cell::new(7, 1_i64 << 40, -3);
    let mut page = Page::new();
    let looks = |page: &Page| {
        [
            home.clone(),
            home.beside([1, 0]),
            home.below(2),
            home.above(2),
        ]
        .map(|cell| page.pixels(&cell))
    };
    let mut states = vec![looks(&page)];
    for (cell, line) in [
        (&home, square([30.0, 30.0], 600.0, RED)),
        (&home.below(2), square([30.0, 30.0], 600.0, BLUE)),
        (
            &home,
            line(BLACK, straight([0.0, 0.0], [400.0, 300.0], 20.0)),
        ),
        (
            &home,
            line(BLUE, straight([10.0, 300.0], [20.0, 300.0], 4.0)),
        ),
        (&home, erased(square([0.0, 0.0], 200.0, RED))),
        (&home, erased(square([0.0, 0.0], 900.0, RED))),
    ] {
        page.paint(cell, line);
        states.push(looks(&page));
    }
    let mut done = std::mem::take(&mut page.done);
    for at in (0..done.len()).rev() {
        done[at].revert(&mut page.arena).unwrap();
        page.follow();
        assert!(looks(&page) == states[at], "undo {at}");
    }
    for (at, edit) in done.iter_mut().enumerate() {
        edit.apply(&mut page.arena).unwrap();
        page.follow();
        assert!(looks(&page) == states[at + 1], "redo {at}");
    }
    done.pop().unwrap().revert(&mut page.arena).unwrap();
    let mut file = SueFile::new();
    file.set_arena(&page.arena);
    let arena = SueFile::from_bytes(&file.to_bytes())
        .unwrap()
        .arena(&sue_core::ComponentRegistry::new())
        .unwrap();
    let mut world = World::default();
    world.follow(&arena, page.picture);
    let other = Page {
        arena,
        world,
        ..Page::new()
    };
    let read = [
        home.clone(),
        home.beside([1, 0]),
        home.below(2),
        home.above(2),
    ]
    .map(|cell| {
        super::super::tile::paint(&other.world, &cell, None).pixels(super::super::tile::WHOLE)
    });
    assert!(read == states[states.len() - 2]);
}

#[test]
fn no_seam_shows_where_panes_meet() {
    // A wide field of soft paint over many cells.
    let home = Cell::new(0, 0, 0);
    let mut page = Page::new();
    page.paint(&home, square([-700.0, -700.0], 2400.0, [0.5; 3]));
    page.paint(
        &home,
        Line {
            knots: straight([-300.0, 512.0], [1300.0, 512.0], 300.0),
            ..soft_line()
        },
    );
    for down in [1_u32, 2, 4, 7] {
        // The tiles on both sides of the corner four panes share.
        let corner = home.beside([1, 1]).below(down);
        let [a, b] = [corner.beside([-1, -1]), corner.beside([0, -1])].map(|at| page.pixels(&at));
        let below = page.pixels(&corner.beside([-1, 0]));
        for at in 1..SIDE - 1 {
            let px = |pixels: &[u8], x: usize, y: usize| pixels[(y * SIDE + x) * 4];
            let across = px(&a, SIDE - 2, at).abs_diff(px(&b, 1, at));
            let along = px(&a, at, SIDE - 2).abs_diff(px(&below, at, 1));
            assert!(across <= 2 && along <= 4, "{down} {at}: {across} {along}");
            // The rim is what the tile beside it has there.
            assert!(px(&a, SIDE - 1, at).abs_diff(px(&b, 1, at)) <= 1);
        }
    }
}

#[test]
fn pixels_fade_out_past_the_cell_they_end_at() {
    // Full up to the very edge of a cell, nothing beyond.
    let home = Cell::new(0, 0, 0);
    let mut page = Page::new();
    page.paint(&home, square([100.0, 100.0], 412.0, BLACK));
    let down = 4;
    let tile = home.beside([1, 0]).below(down).beside([0, 7]);
    let row = |pixels: &[u8]| -> Vec<u8> {
        (1..SIDE - 1)
            .map(|x| pixels[(200 * SIDE + x) * 4])
            .collect()
    };
    let (left, right) = (
        row(&page.pixels(&tile.beside([-1, 0]))),
        row(&page.pixels(&tile)),
    );
    let all: Vec<u8> = left.into_iter().chain(right).collect();
    // From black to white, in small steps.
    assert_eq!((all[400], all[600]), (0, 255));
    for pair in all.windows(2) {
        assert!(pair[1] >= pair[0] && pair[1] - pair[0] < 40, "{pair:?}");
    }
}

#[test]
fn a_pixel_holds_still_however_near_one_looks() {
    let home = Cell::new(0, 0, 0);
    let mut page = Page::new();
    page.paint(&home, square([0.0, 0.0], 256.0, RED));
    page.paint(&home, square([256.0, 0.0], 256.0, BLUE));
    // Where the two meet it goes from the one to the other over a pixel.
    let at = |page: &Page, down: u32, x: i64| {
        let first = home.below(down);
        let cell = first.beside([x, 1_i64 << (down - 2)]);
        let pixels = page.pixels(&cell);
        [0, 1, 2].map(|channel| pixels[(SIDE * 200 + 200) * 4 + channel])
    };
    for down in [12, 19, 20, 21, 30, 40, 50] {
        let half = 1_i64 << (down - 1);
        let quarter = 1_i64 << (down - 2);
        assert_eq!(at(&page, down, quarter), [230, 26, 51], "{down}");
        assert_eq!(at(&page, down, half + quarter), [26, 77, 230], "{down}");
        let middle = at(&page, down, half);
        // That tile begins right between the two pixels, and is as large as
        // an eighth of one at the twelfth level.
        for (is, wanted) in middle.iter().zip([128, 52, 141]) {
            let apart = if down < 19 { 16 } else { 1 };
            assert!(is.abs_diff(wanted) <= apart, "{down} {middle:?}");
        }
        // No step between two tiles there.
        let beside = at(&page, down, half - 1);
        if down >= 19 {
            assert!(middle.iter().zip(beside).all(|(a, b)| a.abs_diff(b) <= 1));
        }
    }
    // What is drawn that deep in lies on it, and goes with an eraser from
    // far out.
    let deep = home.below(2).beside([1, 1]).below(298).beside([5, 5]);
    page.paint(&deep, square([100.0, 100.0], 200.0, BLUE));
    assert_eq!(page.gray(&deep, [200, 200]), 77);
    assert_eq!(page.gray(&deep, [20, 20]), 26);
    page.paint(&home, erased(square([-5.0, -5.0], 600.0, RED)));
    assert_eq!(page.gray(&deep, [200, 200]), 255);
}

/// Lines of all kinds at many levels, one after the other, look the same
/// as pixels as they do as lines, but for the sharpness of a rim.
#[test]
fn any_mix_of_levels_looks_like_its_lines() {
    for seed in 1..=4 {
        let mut dice = Dice(seed * 7919);
        let mut both = Both::new();
        let mut levels = HashSet::new();
        for _ in 0..28 {
            let level = dice.next(5) as i64;
            levels.insert(level);
            let first = Cell::new(level, 0, 0);
            let side = 1_u64 << level;
            let cell = first.beside([dice.next(side) as i64, dice.next(side) as i64]);
            let [x, y] = [0; 2].map(|_| dice.part() * 500.0);
            let radius = 8.0 + dice.part() * 60.0;
            let color = [0; 3].map(|_| dice.part() as f32);
            let [to_x, to_y] = [0; 2].map(|_| dice.part() * 700.0 - 100.0);
            let mut new = match dice.next(3) {
                0 => square([x, y], radius * 4.0, color),
                1 => line(color, straight([x, y], [to_x, to_y], radius)),
                _ => Line {
                    color,
                    knots: straight([x, y], [to_x, to_y], radius),
                    ..soft_line()
                },
            };
            new.opacity = 0.3 + 0.7 * dice.part() as f32;
            if dice.next(4) == 0 {
                new = erased(new);
            }
            both.put(&cell, new);
        }
        for level in -3..=6 {
            let first = Cell::new(0, 0, 0).at_level(level);
            let side = 1_u64 << level.clamp(0, 6);
            let cell = first.beside([dice.next(side) as i64, dice.next(side) as i64]);
            let (mean, _) = both.apart(&cell);
            assert!(mean < 2.0, "{seed} at {level}: {mean}");
        }
    }
}

#[test]
fn a_whole_layer_becomes_pixels_at_once() {
    let home = Cell::new(0, 0, 0);
    let mut dice = Dice(5);
    let (mut lines, mut pixels) = (Page::new(), Page::new());
    for at in 0..40_i64 {
        let cell = home.below((at % 3 * 2) as u32).beside([at % 2, at % 2]);
        let [x, y] = [0; 2].map(|_| dice.part() * 500.0);
        let mut new = square([x, y], 120.0, [0; 3].map(|_| dice.part() as f32));
        if at % 5 == 4 {
            new = erased(line(BLACK, straight([x, y], [300.0, 200.0], 20.0)));
        }
        new.opacity = 0.8;
        lines.put(&cell, new.clone());
        pixels.paint(&cell, new);
    }
    let made: Vec<_> = (lines.world.melt(lines.layer, None, 0).iter())
        .map(|job| job.run(&|| false).unwrap())
        .collect();
    let before = lines.pixels(&home);
    let edit = super::super::super::doc::Edit::new("Rasterize");
    let mut edit = super::rasterized(&lines.arena, edit, lines.layer, made);
    edit.apply(&mut lines.arena).unwrap();
    lines.follow();
    assert!(super::super::is_raster(&lines.arena, lines.layer));
    assert_eq!(lines.world.lines(), 0);
    for cell in [home.clone(), home.below(2), home.below(4), home.above(1)] {
        let (_, most) = apart(&lines.pixels(&cell), &pixels.pixels(&cell));
        // Painted one by one they are rounded more often.
        assert!(most <= 4, "{cell:?}: {most}");
    }
    edit.revert(&mut lines.arena).unwrap();
    lines.follow();
    assert!(lines.pixels(&home) == before);
}

#[test]
fn only_the_tiles_it_is_on_are_told_of_a_pane() {
    let home = Cell::new(2, 3, 3);
    let change = Change {
        panes: vec![std::sync::Arc::new(home.clone())],
        ..Change::default()
    };
    for cell in [
        home.clone(),
        home.beside([1, 0]),
        home.above(5),
        home.below(4),
        home.below(4).beside([-1, 3]),
        home.below(60).beside([12, 99]),
    ] {
        assert!(change.shows_in(&cell), "{cell:?}");
    }
    for cell in [
        home.beside([2, 0]),
        home.below(4).beside([-2, 3]),
        home.beside([2, 2]).below(60),
        home.beside([3, 3]).above(1),
        home.above(12),
    ] {
        assert!(!change.shows_in(&cell), "{cell:?}");
    }
}

/// How long it takes to paint on a raster layer: `cargo test --release
/// melt_cost -- --ignored --nocapture`.
#[test]
#[ignore = "measures, run it by hand"]
fn melt_cost() {
    use sue_core::clock::Instant;
    let home = Cell::new(0, 0, 0);
    let mut page = Page::new();
    let mut dice = Dice(3);
    // A screen full of paint and much small paint under it.
    page.paint(&home, square([-600.0, -600.0], 3000.0, [0.5; 3]));
    for _ in 0..300 {
        let first = home.below(3);
        let cell = first.beside([dice.next(24) as i64, dice.next(16) as i64]);
        page.paint(&cell, line(RED, straight([0.0, 0.0], [700.0, 400.0], 30.0)));
    }
    println!(
        "{} panes",
        super::super::store::cells(&page.arena, page.layer).len()
    );
    for (name, line) in [
        (
            "a long thin line",
            line(BLACK, straight([0.0, 0.0], [1900.0, 1000.0], 3.0)),
        ),
        (
            "a wide soft one",
            Line {
                knots: straight([0.0, 500.0], [1900.0, 600.0], 200.0),
                ..soft_line()
            },
        ),
    ] {
        let order = page.put(&home, line);
        page.done.pop();
        let orders: HashSet<i64> = [order].into();
        let at = Instant::now();
        let jobs = page.world.melt(page.layer, Some(&orders), 0);
        let planned = at.elapsed();
        let count = jobs.len();
        let at = Instant::now();
        let made: Vec<_> = jobs.iter().map(|job| job.run(&|| false).unwrap()).collect();
        let ran = at.elapsed();
        let at = Instant::now();
        let (_, cells) = super::put(&mut page.arena, page.layer, "", made).unwrap();
        let kept = at.elapsed();
        let at = Instant::now();
        let before = page.arena.revision();
        page.follow();
        println!(
            "{name}: {count} cells, planned {planned:?}, made {ran:?} on one core, kept {kept:?} ({} entities), learnt {:?} {before}",
            cells.len(),
            at.elapsed()
        );
    }
    for (name, cell) in [
        ("as it is", home.beside([1, 1])),
        ("one level in", home.below(1).beside([1, 1])),
        ("two levels in", home.below(2).beside([1, 1])),
        ("five levels in", home.below(5).beside([1, 1])),
        ("one level out", home.above(1)),
        ("three levels out", home.above(3)),
        ("three levels out again", home.above(3)),
    ] {
        let at = Instant::now();
        let _ = page.pixels(&cell);
        println!("{name}: a tile in {:?}", at.elapsed());
    }
    let _ = CELL;
}
