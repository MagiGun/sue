use sue_core::ReversibleTransaction;
use sue_model::picture::LayerStyle;

use super::super::line::Kind;
use super::super::tests::{Page, line};
use super::super::tile::{self, WHOLE};
use super::*;

const UPRIGHT: [[f64; 2]; 2] = [[1.0, 0.0], [0.0, 1.0]];

fn stroke(from: [f64; 2], to: [f64; 2], wide: f64) -> Line {
    line(
        [0.0; 3],
        super::super::corners(&[Knot::new(from, wide), Knot::new(to, wide)]),
    )
}

/// Does `motion` to the lines `numbers` and keeps it.
fn go(page: &mut Page, numbers: &HashSet<i64>, motion: &Motion) {
    let lines: Vec<(Cell, Line)> = page
        .world
        .numbered(page.layer, numbers)
        .iter()
        .map(|(home, line)| motion.line(home, line))
        .collect();
    let mut edit = replace(&page.arena, Edit::new("Move"), page.layer, numbers, &lines);
    edit.apply(&mut page.arena).unwrap();
    page.done.push(edit);
    page.follow();
}

#[test]
fn long_numbers_are_multiplied_and_taken_apart() {
    let some = [0, 1, -1, 7, -12_345, 1 << 40, i64::MAX, i64::MIN];
    for a in some {
        for b in some {
            let all = Whole::from(a).times(b);
            let mut bytes = (i128::from(a) * i128::from(b)).to_le_bytes().to_vec();
            assert_eq!(all, Whole::from_bytes(&bytes), "{a} times {b}");
            // And the long way round, with both far beyond 64 bits.
            let far = Whole::from(a).doubled(130).times(b);
            bytes.splice(0..0, [0; 16]);
            assert_eq!(
                far,
                Whole::from_bytes(&bytes).doubled(2),
                "{a} far times {b}"
            );
        }
    }
    let (whole, over) = Whole::from(-5).doubled_apart(-2);
    assert_eq!((whole, over), (Whole::from(-2), 0.75));
    let far = Whole::from(3).doubled(300).plus(1);
    assert_eq!(far.doubled_apart(-300), (Whole::from(3), 0.0));
    let half = Whole::from(-7).doubled(299);
    assert_eq!(half.doubled_apart(-300), (Whole::from(-4), 0.5));
    assert_eq!(
        half.doubled_apart(-3000),
        (Whole::from(-1), 1.0 - 0.5_f64.powi(52))
    );
}

/// A line at every few levels, each in the middle of the one before.
fn deep_page() -> (Page, Vec<Cell>) {
    let mut page = Page::new();
    let mut at = Cell::new(-40, 3, -2);
    let mut cells = Vec::new();
    for turn in 0..12 {
        page.put(
            &at,
            stroke([100.0, 80.0 + f64::from(turn)], [400.0, 300.0], 9.0),
        );
        cells.push(at.clone());
        at = at.below(23).beside([5_000_001, 2_222_223]);
    }
    (page, cells)
}

#[test]
fn a_world_moves_with_all_its_levels() {
    let (mut page, cells) = deep_page();
    let before: Vec<Vec<u8>> = cells.iter().map(|cell| page.pixels(cell)).collect();
    let all = page.world.all_lines(page.layer);
    assert_eq!(all.len(), cells.len());
    // Three cells to the right and one up at the level of the first.
    let from = &cells[0];
    let motion = Motion::new(
        (from, [10.0, 20.0]),
        (from, [10.0 + 3.0 * CELL, 20.0 - CELL]),
        UPRIGHT,
    )
    .unwrap();
    assert!(!motion.is_still());
    go(&mut page, &all, &motion);
    for (cell, before) in cells.iter().zip(&before) {
        let far = u32::try_from(cell.level - from.level).unwrap();
        let there = Cell {
            level: cell.level,
            x: cell.x.plus_all(&Whole::from(3).doubled(far)),
            y: cell.y.plus_all(&Whole::from(-1).doubled(far)),
        };
        assert_eq!(&page.pixels(&there), before, "level {}", cell.level);
    }
    // And back, exactly.
    let mut edit = page.done.pop().unwrap();
    edit.revert(&mut page.arena).unwrap();
    page.follow();
    for (cell, before) in cells.iter().zip(&before) {
        assert_eq!(&page.pixels(cell), before);
    }
}

#[test]
fn a_world_made_twice_as_large_is_one_level_further_out() {
    let (mut page, cells) = deep_page();
    let before: Vec<Vec<u8>> = cells.iter().map(|cell| page.pixels(cell)).collect();
    let all = page.world.all_lines(page.layer);
    // About the corner of the cell where a canvas starts.
    let still = Cell::new(0, 0, 0);
    let motion = Motion::new(
        (&still, [0.0; 2]),
        (&still, [0.0; 2]),
        [[2.0, 0.0], [0.0, 2.0]],
    )
    .unwrap();
    go(&mut page, &all, &motion);
    for (cell, before) in cells.iter().zip(&before) {
        let there = Cell {
            level: cell.level - 1,
            ..cell.clone()
        };
        assert_eq!(&page.pixels(&there), before, "level {}", cell.level);
    }
}

#[test]
fn a_turn_and_the_way_back_leave_a_line_where_it_was() {
    let home = Cell::new(70, 1 << 60, -(1_i64 << 59));
    let about = home.above(9);
    let drawn = stroke([30.0, 60.0], [200.0, 90.0], 4.0);
    let (sin, cos) = 0.7_f64.sin_cos();
    let turn = |s: f64, by: f64| [[cos * s, sin * by * s], [-sin * by * s, cos * s]];
    let there = Motion::new(
        (&about, [77.0, 11.0]),
        (&about, [80.5, 9.0]),
        turn(1.3, 1.0),
    );
    let back = Motion::new(
        (&about, [80.5, 9.0]),
        (&about, [77.0, 11.0]),
        turn(1.0 / 1.3, -1.0),
    );
    let (cell, moved) = there.unwrap().line(&home, &drawn);
    assert_ne!(cell, home);
    let wide = moved.knots[0].radius * 2.0_f64.powi((home.level - cell.level) as i32);
    assert!((wide - 4.0 * 1.3).abs() < 1e-2, "{wide}");
    let (cell, moved) = back.unwrap().line(&cell, &moved);
    let map = cell.map(&home).unwrap();
    for (was, is) in drawn.knots.iter().zip(&moved.knots) {
        let is = is.mapped(&map);
        let off = (was.at[0] - is.at[0]).hypot(was.at[1] - is.at[1]);
        assert!(off < 2e-3, "{was:?} came back as {is:?}");
        assert!((was.radius - is.radius).abs() < 2e-3);
    }
    // Nothing at all is nothing at all.
    let still = Motion::new((&home, [5.0, 6.0]), (&home, [5.0, 6.0]), UPRIGHT).unwrap();
    assert!(still.is_still());
    assert_eq!(still.line(&home, &drawn), store::settled(&home, drawn));
    assert!(Motion::new((&home, [0.0; 2]), (&home, [0.0; 2]), [[0.0; 2]; 2]).is_none());
}

#[test]
fn a_way_drawn_round_lines_takes_what_is_in_them_too() {
    let mut page = Page::new();
    let home = Cell::new(0, 0, 0);
    let inside = page.put(&home, stroke([100.0, 100.0], [200.0, 150.0], 3.0));
    let half = page.put(&home, stroke([180.0, 100.0], [310.0, 100.0], 3.0));
    let crossing = page.put(&home, stroke([-900.0, 120.0], [900.0, 120.0], 3.0));
    let outside = page.put(&home, stroke([400.0, 400.0], [450.0, 450.0], 3.0));
    // A hundred levels in, one in a corner of the way and one just out.
    let deep = |x: i64, y: i64| home.below(100).beside([0, 0]).beside([x, y]);
    let there = |x: f64| Cell {
        x: Whole::from((x / CELL * 1024.0) as i64).doubled(90),
        ..deep(0, 0)
    };
    let mut far = there(120.0);
    far.y = Whole::from((120.0 / CELL * 1024.0) as i64).doubled(90);
    let tiny = page.put(&far, stroke([1.0, 1.0], [40.0, 40.0], 3.0));
    let other = page.put(&there(40.0), stroke([1.0, 1.0], [40.0, 40.0], 3.0));
    let path = [[80.0, 80.0], [260.0, 60.0], [280.0, 200.0], [70.0, 220.0]];
    let picked = page.world.lines_around(page.layer, &home, &path);
    assert_eq!(
        picked,
        HashSet::from([inside, half, tiny]),
        "{crossing} {outside} {other}"
    );
    // The same way as it is told two levels further out.
    let out = path.map(|at| at.map(|v| v / 4.0));
    assert_eq!(
        page.world.lines_around(page.layer, &home.above(2), &out),
        picked
    );
    assert!(
        page.world
            .lines_around(page.layer, &home, &path[..2])
            .is_empty()
    );
    let top = page.world.line_at(page.layer, &home, [185.0, 120.0], 30.0);
    assert_eq!(top, Some(crossing), "what is too small to see is not hit");
    assert_eq!(
        page.world.line_at(page.layer, &home, [20.0, 400.0], 5.0),
        None
    );
}

#[test]
fn what_was_rubbed_out_of_a_line_comes_along_and_nothing_else() {
    let mut page = Page::new();
    let home = Cell::new(0, 0, 0);
    let rub = |from, to| Line {
        kind: Kind::Erase,
        ..stroke(from, to, 6.0)
    };
    let first = page.put(&home, stroke([50.0, 100.0], [250.0, 100.0], 3.0));
    let second = page.put(&home, stroke([50.0, 300.0], [250.0, 300.0], 3.0));
    let own = page.put(&home, rub([240.0, 60.0], [240.0, 140.0]));
    let both = page.put(&home, rub([60.0, 60.0], [60.0, 340.0]));
    let none = page.put(&home, rub([400.0, 60.0], [420.0, 60.0]));
    // Drawn after it was rubbed there: that did nothing to it.
    let after = page.put(&home, stroke([235.0, 130.0], [260.0, 160.0], 3.0));
    let mut picked = HashSet::from([first]);
    page.world.add_erasers(page.layer, &mut picked);
    assert_eq!(picked, HashSet::from([first, own]), "{both} {none} {after}");
    picked.insert(second);
    page.world.add_erasers(page.layer, &mut picked);
    assert_eq!(picked, HashSet::from([first, second, own, both]));
    let mut picked = HashSet::from([after]);
    page.world.add_erasers(page.layer, &mut picked);
    assert_eq!(picked, HashSet::from([after]));
}

#[test]
fn lines_held_in_the_hand_do_not_show_and_show_alone() {
    let mut page = Page::new();
    let home = Cell::new(0, 0, 0);
    let under = page.put(&home, stroke([50.0, 100.0], [250.0, 100.0], 8.0));
    let only_under = page.pixels(&home);
    let near = home.below(30).beside([0, 0]);
    let covered = page.pixels(&near);
    let over = page.put(&home, stroke([50.0, 110.0], [250.0, 90.0], 8.0));
    let veil = Line {
        opacity: 0.5,
        ..stroke([-2000.0, 0.0], [2000.0, 0.0], 900.0)
    };
    let wide = page.put(&home, veil);
    let whole = page.pixels(&home);
    assert_ne!(page.pixels(&near), covered);
    let numbers: Numbers = Arc::new(HashSet::from([over, wide]));
    let lines = page.world.numbered(page.layer, &numbers);
    let (stamp, layer) = (page.world.stamp(), page.world.layer_stamp(page.layer));
    page.world.lift(Some((page.layer, Arc::clone(&numbers))));
    assert!(page.world.stamp() > stamp && page.world.layer_stamp(page.layer) == layer);
    assert_eq!(page.pixels(&home), only_under);
    assert_eq!(
        page.pixels(&near),
        covered,
        "also where it is far too close to see its rim"
    );
    // Alone they are what they are, without paper.
    let alone = World::alone(&lines, LayerStyle::default());
    assert_eq!(alone.lines(), 2);
    let shown = tile::paint(&alone, &home, None).pixels(WHOLE);
    assert_ne!(shown, whole);
    assert!(shown.iter().any(|v| *v > 0));
    assert_eq!(alone.extent().unwrap().rect[0], -2900.0);
    page.world.lift(None);
    assert_ne!(page.world.layer_stamp(page.layer), layer);
    assert_eq!(page.pixels(&home), whole);
    assert!(under < over);
}

#[test]
fn lines_go_where_others_are_and_leave_no_empty_cell() {
    let mut page = Page::new();
    let home = Cell::new(0, 0, 0);
    let one = page.put(&home, stroke([50.0, 100.0], [250.0, 100.0], 3.0));
    let two = page.put(&home, stroke([50.0, 200.0], [250.0, 200.0], 3.0));
    let there = home.beside([2, 0]);
    page.put(&there, stroke([50.0, 100.0], [250.0, 300.0], 3.0));
    let before = [page.pixels(&home), page.pixels(&there)];
    let count = |page: &Page| store::cells(&page.arena, page.layer).len();
    assert_eq!(count(&page), 2);
    let motion = |by: f64| Motion::new((&home, [0.0; 2]), (&home, [by, 0.0]), UPRIGHT).unwrap();
    // Within its own cell, then to the other, where one is already.
    go(&mut page, &HashSet::from([one]), &motion(20.0));
    assert_eq!((count(&page), page.world.lines()), (2, 3));
    go(&mut page, &HashSet::from([one, two]), &motion(1024.0));
    assert_eq!((count(&page), page.world.lines()), (1, 3));
    assert_eq!(page.world.all_lines(page.layer).len(), 3);
    // All of a cell within it: there is a cell after it too.
    let all = page.world.all_lines(page.layer);
    go(&mut page, &all, &motion(8.0));
    assert_eq!((count(&page), page.world.lines()), (1, 3));
    for mut edit in page.done.drain(3..).rev().collect::<Vec<_>>() {
        edit.revert(&mut page.arena).unwrap();
    }
    page.follow();
    assert_eq!([page.pixels(&home), page.pixels(&there)], before);
}

#[test]
fn lines_of_many_cells_are_each_in_their_place_alone() {
    let (mut page, cells) = deep_page();
    // The one that reaches the farthest is not the first.
    let far = cells[0].beside([4, -3]);
    page.put(&far, stroke([100.0, 100.0], [300.0, 100.0], 9.0));
    let numbers = page.world.all_lines(page.layer);
    let lines = page.world.numbered(page.layer, &numbers);
    let homes: HashSet<Cell> = lines.iter().map(|(home, _)| (**home).clone()).collect();
    assert!(homes.len() > 1, "in more than one cell");
    let alone = World::alone(&lines, LayerStyle::default());
    assert_eq!(alone.lines(), lines.len());
    let around = [&alone, &page.world].map(|world| {
        let all = world.extent().unwrap();
        all.within(&cells[0])
    });
    assert_eq!(around[0], around[1], "the box around them");
    for cell in cells.iter().chain(&homes) {
        // The page has white paper, and what is alone has none.
        let on_paper = page.pixels(cell);
        let without = tile::paint(&alone, cell, None).pixels(WHOLE);
        for (a, b) in on_paper.chunks(4).zip(without.chunks(4)) {
            let part = f32::from(b[3]) / 255.0;
            let mixed = f32::from(b[1]).mul_add(part, 255.0 * (1.0 - part));
            assert!((f32::from(a[1]) - mixed).abs() < 2.0, "{a:?} and {b:?}");
        }
    }
}
