use sue_core::ReversibleTransaction;

use super::super::line::Kind;
use super::super::tests::{Page, line};
use super::super::{corners, fitted};
use super::*;

const BLACK: [f32; 3] = [0.0; 3];

/// A wave along the middle of the cell, its width and strength changing.
fn wave() -> Vec<Knot> {
    let points: Vec<Knot> = (0..=200)
        .map(|at| {
            let t = f64::from(at) / 200.0;
            let mut knot = Knot::new(
                [20.0 + 460.0 * t, 250.0 + 60.0 * (t * 11.0).sin()],
                2.0 + 3.0 * t,
            );
            knot.strength = 1.0 - 0.5 * t as f32;
            knot
        })
        .collect();
    fitted(&points)
}

fn upright(x: f64) -> Line {
    line(
        BLACK,
        corners(&[Knot::new([x, 50.0], 2.0), Knot::new([x, 450.0], 2.0)]),
    )
}

/// Erases at `at` of `cell` and keeps it; what was cut.
fn erase(page: &mut Page, cell: &Cell, at: [f64; 2], radius: f64) -> Cut {
    let cut = page.world.cut_at(page.layer, cell, at, radius, 1.0);
    if !cut.gone.is_empty() {
        let (mut edit, cells) = page.world.exchange(
            &page.arena,
            Edit::new("Erase"),
            page.layer,
            &cut.gone,
            &cut.left,
        );
        let before = page.arena.revision();
        edit.apply(&mut page.arena).unwrap();
        page.done.push(edit);
        assert!(
            page.world
                .follow_some(&page.arena, before, page.layer, &cells)
                .is_some()
        );
        // And nothing else is different.
        assert!(page.world.is_up_to_date(&page.arena));
    }
    cut
}

fn all(page: &Page) -> Vec<(Cell, Line)> {
    let mut lines: Vec<(Cell, Line)> = page
        .world
        .shown()
        .map(|(cell, line)| ((**cell).clone(), (**line).clone()))
        .collect();
    lines.sort_by_key(|(_, line)| line.order);
    lines
}

/// The stretches of a line look just as the line does there: the same
/// way, width and strength at every place.
#[test]
fn a_stretch_of_a_line_is_the_line_there() {
    let whole = line(BLACK, wave());
    let count = whole.pieces().count() as f64;
    let (from, to) = (count * 0.31, count * 0.77);
    let part = stretch(&whole, from, to).unwrap();
    assert!(part.is_whole());
    let place = |line: &Line, at: f64| {
        let on = (at.floor() as usize).min(line.knots.len() / 2 - 1);
        let piece = line.pieces().nth(on).unwrap();
        along(&piece, at - on as f64)
    };
    // Its first and last curves are parts of curves.
    let ends = [from, from.ceil(), to.floor(), to];
    for (piece, [a, b]) in [
        (0.0, [ends[0], ends[1]]),
        (part.pieces().count() as f64 - 1.0, [ends[2], ends[3]]),
    ] {
        for step in 0..=10 {
            let t = f64::from(step) / 10.0;
            let (is, was) = (place(&part, piece + t), place(&whole, a + (b - a) * t));
            assert!(apart(is.at, was.at) < 1e-3, "{is:?} {was:?}");
            assert!((is.radius - was.radius).abs() < 1e-3);
            assert!((is.strength - was.strength).abs() < 1e-3);
        }
    }
    // The ones between are the very same.
    let between = part.knots.len() - 4;
    let first = from.ceil() as usize * 2;
    assert!(part.knots[2..2 + between] == whole.knots[first..first + between]);
    assert!(stretch(&whole, 0.0, count).unwrap() == whole);
    assert!(stretch(&whole, 1.5, 1.5).is_none());
}

#[test]
fn what_lies_between_two_crossings_goes_and_the_rest_stays() {
    let here = Cell::new(0, 0, 0);
    let mut page = Page::new();
    let first = page.put(&here, line(BLACK, wave()));
    for x in [150.0, 300.0] {
        page.put(&here, upright(x));
    }
    let above = page.put(&here, line([1.0, 0.0, 0.0], wave()));
    let (before, looked) = (all(&page), page.pixels(&here));

    // Only the lowest of the two waves is under an eraser this far down.
    let cut = erase(&mut page, &here, [225.0, 50.0], 4.0);
    assert!(cut.gone.is_empty() && !cut.filled);
    let cut = erase(
        &mut page,
        &here,
        [225.0, 250.0 + 60.0 * (4.9_f64).sin()],
        6.0,
    );
    assert_eq!((cut.gone.len(), cut.left.len()), (2, 4), "both waves");
    let after = all(&page);
    assert_eq!(after.len(), 6);
    // Each in the place of the line it was cut from, and the two uprights
    // are the lines they were.
    let orders: Vec<bool> = after.iter().map(|(_, line)| line.order < above).collect();
    assert_eq!(orders, [true, true, true, true, false, false]);
    assert_eq!(after[0].1.order, first);
    assert!(after[1].1.order < before[1].1.order);
    for kept in &before[1..3] {
        assert!(after.contains(kept));
    }
    for (_, line) in [&after[0], &after[4]] {
        let end = line.knots[line.knots.len() - 1].at;
        assert!((end[0] - 150.0).abs() < 1e-3, "{end:?}");
    }
    for (_, line) in [&after[1], &after[5]] {
        assert!((line.knots[0].at[0] - 300.0).abs() < 1e-3);
    }
    // Away from the piece that went all pixels are the same ones, but for
    // the last bit near the cuts: half a curve is rounded otherwise.
    let now = page.pixels(&here);
    let side = now.len() / 4;
    let side = (side as f64).sqrt() as usize;
    let (mut gone, mut most) = (0, (0, 0, 0));
    for y in 0..side {
        for x in 0..side {
            let at = (y * side + x) * 4;
            let off = (0..4).map(|c| now[at + c].abs_diff(looked[at + c])).max();
            let off = off.unwrap();
            if (145..=307).contains(&x) {
                gone += usize::from(off > 0);
            } else {
                most = most.max((off, x, y));
            }
        }
    }
    assert!(gone > 500, "{gone}");
    assert!(most.0 <= 1, "{most:?}");

    // Undo and redo.
    let mut edit = page.done.pop().unwrap();
    edit.revert(&mut page.arena).unwrap();
    page.follow();
    assert!(all(&page) == before);
    assert!(page.pixels(&here) == looked);
    edit.apply(&mut page.arena).unwrap();
    page.follow();
    assert!(all(&page) == after && page.pixels(&here) == now);
}

#[test]
fn an_end_goes_up_to_the_first_crossing_and_a_free_line_goes_whole() {
    let here = Cell::new(0, 0, 0);
    let flat = |from: f64, to: f64| {
        line(
            BLACK,
            corners(&[Knot::new([from, 250.0], 3.0), Knot::new([to, 250.0], 3.0)]),
        )
    };
    let mut page = Page::new();
    page.put(&here, flat(50.0, 400.0));
    page.put(&here, upright(300.0));
    page.put(&here, upright(450.0));
    let cut = erase(&mut page, &here, [380.0, 250.0], 5.0);
    assert_eq!((cut.gone.len(), cut.left.len()), (1, 1));
    let after = all(&page);
    assert_eq!(after.len(), 3);
    let end = after[0].1.knots[2].at;
    assert!((end[0] - 300.0).abs() < 1e-3, "{end:?}");
    // The end that lies on the upright one counts as a crossing of that.
    let cut = erase(&mut page, &here, [300.0, 100.0], 5.0);
    assert_eq!(cut.left.len(), 1);
    let (_, rest) = &all(&page)[1];
    assert!((rest.knots[0].at[1] - 250.0).abs() < 1e-3);
    // One that nothing crosses goes whole.
    let cut = erase(&mut page, &here, [450.0, 100.0], 5.0);
    assert_eq!((cut.gone.len(), cut.left.len()), (1, 0));
    // Lines that erase and filled shapes stay.
    let mut page = Page::new();
    page.put(
        &here,
        Line {
            kind: Kind::Shape,
            ..line(
                BLACK,
                corners(
                    &[[50.0, 50.0], [300.0, 50.0], [300.0, 300.0], [50.0, 50.0]]
                        .map(|at| Knot::new(at, 0.0)),
                ),
            )
        },
    );
    page.put(
        &here,
        Line {
            kind: Kind::Erase,
            ..upright(150.0)
        },
    );
    let cut = erase(&mut page, &here, [150.0, 60.0], 5.0);
    assert!(cut.gone.is_empty() && cut.filled);
}

/// Lines of other levels cross one too, if they can be seen, and however
/// much further in the crossing is looked at.
#[test]
fn lines_of_other_levels_cross_a_line() {
    let here = Cell::new(0, 0, 0);
    let flat = line(
        BLACK,
        corners(&[
            Knot::new([40.0, 250.0], 3.0),
            Knot::new([470.0, 250.0], 3.0),
        ]),
    );
    for deep in [3_i64, 8] {
        let mut page = Page::new();
        page.put(&here, flat.clone());
        // Drawn that much further in, a screen high there.
        let times = f64::from(1_u32 << deep);
        for x in [100.0, 102.0] {
            let inner = here.at_level(deep);
            let tile = [x, 250.0].map(|v| (v * times / 512.0).floor());
            let cell = inner.beside(tile.map(|v| v as i64));
            let at = [x * times - tile[0] * 512.0, 250.0 * times - tile[1] * 512.0];
            page.put(
                &cell,
                line(
                    BLACK,
                    corners(&[
                        Knot::new([at[0], at[1] - 200.0], 2.0),
                        Knot::new([at[0], at[1] + 200.0], 2.0),
                    ]),
                ),
            );
        }
        // From here they are 400 / 8 pixels high, or 400 / 256.
        let before = all(&page);
        let cut = page
            .world
            .cut_at(page.layer, &here, [101.0, 250.0], 0.5, 1.0);
        assert_eq!(cut.left.len(), 2, "{deep}");
        let ends = [cut.left[0].1.knots[2].at[0], cut.left[1].1.knots[0].at[0]];
        assert!((ends[0] - 100.0).abs() < 1e-3 && (ends[1] - 102.0).abs() < 1e-3);
        // From too far out to see them, the whole line goes.
        let out = here.at_level(-4);
        let cut = page
            .world
            .cut_at(page.layer, &out, [101.0 / 16.0, 250.0 / 16.0], 1.0, 1.0);
        let left = cut.left.iter().filter(|(home, _)| home.level == 0).count();
        assert_eq!(left, if deep == 3 { 2 } else { 0 });
        // And from as far in as they are.
        let near = before[1].0.clone();
        let map = here.map(&near).unwrap();
        erase(&mut page, &near, map.at([101.0, 250.0]), 3.0);
        assert_eq!(all(&page).len(), 4);
    }
}

/// A stroke kept as several parts is one line: it is taken up to the
/// crossings on other parts of it, and what is left are two lines.
#[test]
fn the_parts_of_a_stroke_are_cut_as_one_line() {
    let here = Cell::new(0, 0, 0);
    let mut page = Page::new();
    let first = page.world.next(page.layer);
    for (at, x) in [50.0, 150.0, 250.0, 350.0].into_iter().enumerate() {
        let mut part = line(
            BLACK,
            corners(&[
                Knot::new([x, 250.0], 3.0),
                Knot::new([x + 100.0, 250.0], 3.0),
            ]),
        );
        part.part = at as u32 + 1;
        part.order = first + at as i64;
        let known = page.world.entity(page.layer, &here);
        let (mut edit, _) = store::add(Edit::new("Part"), page.layer, known, &here, &[part]);
        edit.apply(&mut page.arena).unwrap();
        page.follow();
    }
    page.put(&here, upright(100.0));
    page.put(&here, upright(300.0));
    let cut = erase(&mut page, &here, [200.0, 250.0], 5.0);
    assert_eq!((cut.gone.len(), cut.left.len()), (4, 3));
    let after = all(&page);
    let strokes: Vec<Option<i64>> = after.iter().map(|(_, line)| line.stroke()).collect();
    assert_eq!(after.len(), 5);
    // The first part up to the crossing, and the third from it on with the
    // fourth, which are a stroke of their own.
    assert_eq!(strokes[0], Some(first - 1));
    assert!(strokes[1].is_some() && strokes[1] == strokes[2] && strokes[1] != strokes[0]);
    assert_eq!(after[0].1.knots[2].at[0], 100.0);
    assert_eq!(after[1].1.knots[0].at[0], 300.0);
    assert_eq!([after[1].1.part, after[2].1.part], [1, 2]);
    // The next line lies on top of all of it.
    assert!(page.world.next(page.layer) > after[4].1.order);
}

/// A number from 0 to 1, always the same ones.
fn chance(seed: &mut u64) -> f64 {
    *seed = seed
        .wrapping_mul(6_364_136_223_846_793_005)
        .wrapping_add(1_442_695_040_888_963_407);
    (*seed >> 40) as f64 / f64::from(1 << 24)
}

/// `count` short and long lines all over a few cells and levels.
fn crowd(page: &mut Page, count: usize, seed: u64) {
    let mut seed = seed;
    let mut next = || chance(&mut seed);
    for _ in 0..count {
        let level = (next() * 5.0) as i64;
        let wide = f64::from(1_u32 << level) * 2.0;
        let cell = Cell::new(0, 0, 0)
            .at_level(level)
            .beside([0; 2].map(|_| (next() * wide) as i64));
        let (from, turn) = ([0; 2].map(|_| next() * 512.0), next() * 6.3);
        let (bow, long) = (next() * 3.0 - 1.5, 20.0 + next() * next() * 900.0);
        let points: Vec<Knot> = (0..=20)
            .map(|at| {
                let t = f64::from(at) / 20.0;
                let (sin, cos) = (turn + bow * t).sin_cos();
                let by = long * t;
                Knot::new([from[0] + by * cos, from[1] + by * sin], 0.5 + 3.0 * t)
            })
            .collect();
        page.put(&cell, line(BLACK, fitted(&points)));
    }
}

/// Every place where other lines cross a part of a stroke: each of them
/// held against it, however far away it is.
fn all_crossings(world: &World, parts: &[Placed], part: usize, sight: Sight<'_>) -> Vec<f64> {
    let (home, line) = &parts[part];
    let pixel = sight.pixel * sight.cell.map(home).unwrap().scale;
    let mut out = Vec::new();
    for (at, other) in world.shown() {
        if parts.iter().any(|(_, part)| Arc::ptr_eq(part, other)) {
            continue;
        }
        let map = at.map(home).unwrap();
        let knots: Vec<Knot> = other.knots.iter().map(|knot| knot.mapped(&map)).collect();
        let around = room(&knots);
        if (around[2] - around[0]).max(around[3] - around[1]) < pixel {
            continue;
        }
        let ways = (knots.windows(3).step_by(2)).map(|knots| [knots[0], knots[1], knots[2]]);
        for way in ways.chain(ends(&knots, pixel * 0.5)) {
            for (at, piece) in line.pieces().enumerate() {
                let on = [at as f64, at as f64 + 1.0];
                cross(&piece, on, &way, pixel * 0.05, HALVES * 2, &mut out);
            }
        }
    }
    out
}

/// A crossing is looked for from the eraser outwards, and it is the one
/// that a look at every line there is finds.
#[test]
fn the_nearest_crossing_is_found_without_a_look_at_the_rest() {
    let mut page = Page::new();
    crowd(&mut page, 500, 11);
    let (mut seed, mut looked, mut crossed) = (3, 0, 0);
    let layer = page.layer;
    for zoom in [-3_i64, 0, 2, 5] {
        let times = 2.0_f64.powi(zoom as i32);
        for _ in 0..60 {
            // Somewhere on a line, in units of a cell of that level.
            let all: Vec<Placed> = (page.world.shown())
                .map(|(cell, line)| (Arc::clone(cell), Arc::clone(line)))
                .collect();
            let (home, line) = &all[(chance(&mut seed) * all.len() as f64) as usize];
            let knot = line.knots[line.knots.len() / 3];
            let first = home.at_level(zoom);
            let at = home.map(&first).unwrap().at(knot.at);
            let by = at.map(|v| (v / 512.0).floor());
            let cell = first.beside(by.map(|v| v as i64));
            let at = [0, 1].map(|axis| at[axis] - by[axis] * 512.0);
            let sight = Sight {
                cell: &cell,
                pixel: 0.8,
            };
            let radius = 2.0 * times.clamp(0.5, 2.0);
            for (home, line) in page.world.touched(layer, &cell, [at; 2], radius) {
                let parts = vec![(home, line)];
                let hit = nearest(&parts, sight, at).unwrap();
                let every = all_crossings(&page.world, &parts, 0, sight);
                let back = last(every.iter().copied().filter(|v| *v < hit.along));
                let on = first_of(&every, hit.along);
                let layer = page.world.layer(layer).unwrap();
                let found = [false, true]
                    .map(|ahead| crossing(layer, &parts, hit, ahead, sight).map(|at| at.along));
                assert_eq!(found, [back, on], "zoom {zoom}");
                looked += 1;
                crossed += found.iter().flatten().count();
            }
        }
    }
    assert!(looked > 200 && crossed > 200, "{looked} {crossed}");
}

fn first_of(every: &[f64], from: f64) -> Option<f64> {
    first(every.iter().copied().filter(|v| *v > from))
}

/// Line by line, with a stop after each, comes to the same.
#[test]
fn a_place_looked_at_line_by_line_is_cut_the_same() {
    let here = Cell::new(0, 0, 0);
    let mut page = Page::new();
    crowd(&mut page, 1000, 7);
    let mut most = 0;
    for at in [[200.0, 250.0], [400.0, 300.0], [700.0, 650.0]] {
        let whole = page.world.cut_at(page.layer, &here, at, 40.0, 1.0);
        let mut slow = Cutting::new(&page.world, page.layer, &here, at, [40.0, 1.0]);
        let mut times = 1;
        while !slow.go_on(&page.world, &|| true) {
            times += 1;
        }
        let slow = slow.done();
        assert!(slow.gone == whole.gone && slow.left == whole.left);
        most = times.max(most);
        // A number each.
        erase(&mut page, &here, at, 40.0);
        let lines = all(&page);
        assert!(lines.windows(2).all(|two| two[0].1.order < two[1].1.order));
    }
    assert!(most > 10, "{most}");
}

/// What one place of the eraser costs among 20,000 lines.
#[test]
#[ignore = "prints times, to be run by hand"]
fn cut_cost() {
    let here = Cell::new(0, 0, 0);
    let mut page = Page::new();
    let mut edit = Edit::new("Many");
    let mut order = Line::ROOM;
    for cell in 0..400_i64 {
        let cell = here.beside([cell % 20, cell / 20]);
        let lines: Vec<Line> = (0..50)
            .map(|at| {
                order = Line::after(order);
                let x = 10.0 * f64::from(at);
                let mut one = line(BLACK, wave());
                for knot in &mut one.knots {
                    knot.at = [knot.at[0] * 0.3 + x, knot.at[1] + x * 0.3];
                }
                one.order = order;
                one
            })
            .collect();
        edit = store::add(edit, page.layer, None, &cell, &lines).0;
    }
    edit.apply(&mut page.arena).unwrap();
    page.follow();
    let places = [
        ([200.0, 250.0], 6.0),
        ([1700.0, 2300.0], 6.0),
        // As from far out, with very many lines under the tip.
        ([4000.0, 5300.0], 60.0),
        ([3000.0, 3300.0], 200.0),
    ];
    for (at, radius) in places {
        let began = sue_core::clock::Instant::now();
        let cut = page.world.cut_at(page.layer, &here, at, radius, 1.0);
        let found = began.elapsed();
        let began = sue_core::clock::Instant::now();
        let (mut edit, cells) = page.world.exchange(
            &page.arena,
            Edit::new("Cut"),
            page.layer,
            &cut.gone,
            &cut.left,
        );
        let before = page.arena.revision();
        edit.apply(&mut page.arena).unwrap();
        page.world
            .follow_some(&page.arena, before, page.layer, &cells);
        println!(
            "{} of {} lines: found in {found:?}, done in {:?}",
            cut.gone.len(),
            page.world.lines(),
            began.elapsed()
        );
    }
}
