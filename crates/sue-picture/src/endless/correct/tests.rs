use sue_core::ReversibleTransaction;

use super::super::brush::{Brush, Brushed};
use super::super::tests::{Page, line};
use super::super::{corners, fitted};
use super::*;
use crate::doc::Edit;

const BLACK: [f32; 3] = [0.0; 3];

const HERE: [f64; 2] = [250.0, 250.0];

/// A bow through the middle of the cell, `wide` units wide.
fn bow(wide: f64) -> Line {
    let points: Vec<Knot> = (0..=200)
        .map(|at| {
            let t = f64::from(at) / 200.0;
            let way = (t - 0.5) * 3.0;
            Knot::new(
                [20.0 + 460.0 * t, 250.0 + 40.0 * way * way * (way * 0.5)],
                wide * 0.5,
            )
        })
        .collect();
    line(BLACK, fitted(&points))
}

/// What `mend` does at `at` of `cell`, done and kept.
fn mended(page: &mut Page, cell: &Cell, at: [f64; 2], radius: f64, mend: &Mend) -> Cut {
    let none = HashSet::new();
    let mut work = Mending::new(
        &page.world,
        page.layer,
        cell,
        at,
        [radius, 1.0],
        mend,
        &none,
    );
    while !work.go_on(&page.world, &|| true) {}
    let (cut, _) = work.done();
    if !cut.gone.is_empty() {
        let edit = Edit::new("Correct");
        let (mut edit, cells) =
            (page.world).exchange(&page.arena, edit, page.layer, &cut.gone, &cut.left);
        let before = page.arena.revision();
        edit.apply(&mut page.arena).unwrap();
        page.done.push(edit);
        (page.world)
            .follow_some(&page.arena, before, page.layer, &cells)
            .unwrap();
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

fn adjust(how: Widen, by: f64, whole: bool) -> Mend {
    Mend::Width { how, by, whole }
}

/// Places on `line`, close to each other.
fn places(line: &Line) -> Vec<Knot> {
    line.pieces()
        .flat_map(|piece| (0..=32).map(move |at| along(&piece, f64::from(at) / 32.0)))
        .collect()
}

/// How far `line` is from `at` at least, and how wide it is there.
fn there(line: &Line, at: [f64; 2]) -> (f64, f64) {
    places(line)
        .windows(2)
        .map(|pair| {
            let t = nearest_on(pair[0].at, pair[1].at, at);
            let knot = pair[0].mix(&pair[1], t);
            (apart(knot.at, at), knot.radius * 2.0)
        })
        .min_by(|a, b| a.0.total_cmp(&b.0))
        .unwrap()
}

/// Each of the ways a width is changed does what its name says at the
/// middle of the brush, less and less away from it and nothing past its
/// reach, and the line goes where it went.
#[test]
fn a_width_changes_under_the_brush_and_nowhere_else() {
    let here = Cell::new(0, 0, 0);
    for (how, by, wide) in [
        (Widen::Thicken, 8.0, 12.0),
        (Widen::Narrow, 8.0, 8.0),
        (Widen::ScaleUp, 8.0, 10.5),
        (Widen::ScaleDown, 8.0, 9.5),
        (Widen::Fix, 4.0, 4.0),
    ] {
        let mut page = Page::new();
        page.put(&here, bow(10.0));
        let other = page.put(
            &here,
            line(
                BLACK,
                corners(&[
                    Knot::new([30.0, 400.0], 3.0),
                    Knot::new([480.0, 400.0], 3.0),
                ]),
            ),
        );
        let before = all(&page);
        let cut = mended(&mut page, &here, HERE, 30.0, &adjust(how, by, false));
        assert_eq!((cut.gone.len(), cut.left.len()), (1, 1), "{how:?}");
        let after = all(&page);
        assert!(after[1] == before[1] && after[1].1.order == other);
        let (was, is) = (&before[0].1, &after[0].1);
        assert_eq!(is.order, was.order);
        let (_, now) = there(is, HERE);
        assert!((now - wide).abs() < 0.1, "{how:?}: {now}");
        // As wide as the numbers say at every place, on the same way.
        for knot in places(is) {
            let (off, _) = there(was, knot.at);
            assert!(off < 0.15, "{how:?}: {off} away");
            let weight = smooth(1.0 - apart(knot.at, HERE) / 32.5);
            let step = if how == Widen::Fix { 1.0 } else { 0.25 };
            let wanted = widened(&Knot::new(knot.at, 5.0), how, by, [weight, step], 1.0);
            let wide = knot.radius * 2.0;
            assert!((wide - wanted).abs() < 0.15, "{how:?}: {wide} {wanted}");
        }
        // What lies past its reach is the very same.
        let kept: Vec<Piece> = is.pieces().collect();
        let past = |piece: &Piece| off(&room(piece), HERE) > 33.0;
        let far: Vec<Piece> = was.pieces().filter(past).collect();
        assert!(far.len() > 4 && far.iter().all(|piece| kept.contains(piece)));
        assert!(is.knots.len() < was.knots.len() + 40, "{}", is.knots.len());
        // And one step back is what was there.
        let mut edit = page.done.pop().unwrap();
        edit.revert(&mut page.arena).unwrap();
        page.follow();
        assert!(all(&page) == before);
    }
}

/// All along the line, once however often the brush comes over it, on all
/// parts of a stroke.
#[test]
fn a_whole_line_changes_once() {
    let here = Cell::new(0, 0, 0);
    let mut page = Page::new();
    let first = Line::after(Line::after(0));
    for (at, [from, to]) in [[30.0, 200.0], [200.0, 480.0]].into_iter().enumerate() {
        let ends = [from, to].map(|x| Knot::new([x, 250.0], 4.0));
        let part = Line {
            part: at as u32 + 1,
            order: first + at as i64 + 1,
            ..line(BLACK, corners(&ends))
        };
        page.put(&here, part);
    }
    let parts = all(&page);
    assert!(parts.iter().all(|(_, line)| line.part > 0));
    let mend = adjust(Widen::Thicken, 6.0, true);
    let none = HashSet::new();
    let mut work = Mending::new(
        &page.world,
        page.layer,
        &here,
        [100.0, 250.0],
        [10.0, 1.0],
        &mend,
        &none,
    );
    assert!(work.go_on(&page.world, &|| false));
    let (cut, done) = work.done();
    assert_eq!((cut.gone.len(), cut.left.len()), (2, 2));
    for (_, line) in &cut.left {
        assert!(
            line.knots
                .iter()
                .all(|knot| (knot.radius - 7.0).abs() < 1e-6)
        );
        assert_eq!(line.knots.len(), 3);
    }
    // It is done with.
    let work = Mending::new(
        &page.world,
        page.layer,
        &here,
        [300.0, 250.0],
        [10.0, 1.0],
        &mend,
        &done,
    );
    assert!(work.left.is_empty());
}

/// However many places a drag has, the line gets no more curves than its
/// width needs, and it can be narrowed as far as one likes without being
/// lost.
#[test]
fn many_places_leave_few_curves_and_a_line() {
    let here = Cell::new(0, 0, 0);
    let mut page = Page::new();
    page.put(&here, bow(10.0));
    let before = all(&page)[0].1.knots.len();
    let way: Vec<[f64; 2]> = places(&all(&page)[0].1)
        .iter()
        .map(|knot| knot.at)
        .collect();
    let go = |page: &mut Page, mend: &Mend| {
        let mut last = [f64::INFINITY; 2];
        for at in &way {
            if apart(last, *at) >= 10.0 {
                mended(page, &here, *at, 20.0, mend);
                last = *at;
            }
        }
    };
    go(&mut page, &adjust(Widen::Thicken, 4.0, false));
    let wide = all(&page)[0].1.clone();
    assert!(
        wide.knots.len() < before + 140,
        "{before} {}",
        wide.knots.len()
    );
    let middle = there(&wide, HERE).1;
    assert!((11.5..14.0).contains(&middle), "{middle}");
    for _ in 0..12 {
        go(&mut page, &adjust(Widen::Narrow, 30.0, false));
    }
    let thin = all(&page)[0].1.clone();
    assert!(thin.is_whole());
    let least = there(&thin, HERE).1;
    assert!((0.09..0.2).contains(&least), "{least}");
}

/// As wide as the pen was pressed where it went along the line.
#[test]
fn a_trace_gives_a_line_the_width_it_was_pressed_with() {
    let here = Cell::new(0, 0, 0);
    let mut page = Page::new();
    page.put(&here, bow(10.0));
    let on: Vec<[f64; 2]> = places(&all(&page)[0].1)
        .iter()
        .map(|knot| knot.at)
        .collect();
    let (from, to) = (on.len() / 4, on.len() * 3 / 4);
    let path: Vec<([f64; 2], f64)> = on[from..to]
        .iter()
        .enumerate()
        .map(|(at, place)| {
            let t = at as f64 / (to - from) as f64;
            ([place[0], place[1] + 3.0], 1.0 - 0.8 * t)
        })
        .collect();
    let trace = Mend::Trace(Arc::new(Trace::new(&path, 16.0)));
    let was = all(&page)[0].1.clone();
    let cut = mended(&mut page, &here, path[0].0, 16.0, &trace);
    assert_eq!(cut.left.len(), 1);
    let line = all(&page)[0].1.clone();
    for part in 1..10 {
        let at = path[path.len() * part / 10].0;
        let wanted = 10.0 * (1.0 - 0.08 * part as f64);
        let (_, wide) = there(&line, at);
        assert!((wide - wanted).abs() < 0.3, "{part}: {wide} {wanted}");
    }
    assert!(line.knots[..5] == was.knots[..5]);
    assert_eq!(
        line.knots[line.knots.len() - 1],
        was.knots[was.knots.len() - 1]
    );
}

/// A line with a brush keeps what the pen did, and its dabs reach as far
/// as it is wide now.
#[test]
fn a_line_with_a_brush_keeps_what_the_pen_did() {
    let here = Cell::new(0, 0, 0);
    let mut page = Page::new();
    let mut drawn = bow(10.0);
    let preset = sue_model::BrushPreset::default();
    let brush = Brush::of(crate::vector::LineBrush {
        preset,
        pictures: Vec::new(),
    });
    let count = drawn.knots.len() / 2 + 1;
    let pens: Vec<Pen> = (0..count)
        .map(|at| Pen {
            pressure: 0.2 + 0.7 * at as f32 / count as f32,
            time: at as f32 * 0.1,
            ..Pen::default()
        })
        .collect();
    let brushed = Brushed::new(brush, 7, BLACK, &here, 1.0).along(&drawn.knots, &pens);
    drawn.brushed = Some(Arc::new(brushed));
    page.put(&here, drawn);
    let was = all(&page)[0].1.clone();
    mended(
        &mut page,
        &here,
        HERE,
        30.0,
        &adjust(Widen::Thicken, 40.0, false),
    );
    let is = all(&page)[0].1.clone();
    let [old, new] = [&was, &is].map(|line| line.brushed.clone().unwrap());
    assert!(is.is_whole() && is.knots.len() > was.knots.len());
    assert_eq!(
        (old.seed, old.unit, old.paper),
        (new.seed, new.unit, new.paper)
    );
    // At every place as it was: between two knots it is what lies between.
    for (at, knot) in is.knots.iter().step_by(2).enumerate() {
        let mut best = (f64::INFINITY, 0.0);
        for (on, piece) in was.pieces().enumerate() {
            for step in 0..=64 {
                let t = f64::from(step) / 64.0;
                let away = apart(along(&piece, t).at, knot.at);
                if away < best.0 {
                    let pen = old.pens.at(on).mix(&old.pens.at(on + 1), t as f32);
                    best = (away, pen.pressure);
                }
            }
        }
        assert!((new.pens.at(at).pressure - best.1).abs() < 0.01);
    }
}

/// What was drawn much farther out than it is looked at now stays, and it
/// is said.
#[test]
fn a_line_from_far_out_stays() {
    let here = Cell::new(0, 0, 0);
    let mut page = Page::new();
    page.put(&here, bow(10.0));
    let before = all(&page);
    let deep = here.at_level(16);
    let at = here.map(&deep).unwrap().at(all(&page)[0].1.knots[6].at);
    let by = at.map(|v| (v / 512.0).floor());
    let cell = deep.beside(by.map(|v| v as i64));
    let at = [0, 1].map(|axis| at[axis] - by[axis] * 512.0);
    let cut = mended(
        &mut page,
        &cell,
        at,
        30.0,
        &adjust(Widen::Thicken, 4.0, false),
    );
    assert!(cut.far && cut.gone.is_empty());
    assert!(all(&page) == before);
}

/// The lines of the page that are one each, whatever parts they have.
fn strokes(page: &Page) -> HashSet<One> {
    all(page).iter().map(|(_, line)| one(line)).collect()
}

/// A line that goes up and down by `high` units all along its way.
fn rough(y: f64, high: f64) -> Line {
    let points: Vec<Knot> = (0..=400)
        .map(|at| {
            let x = 40.0 + 430.0 * f64::from(at) / 400.0;
            Knot::new([x, y + high * (x * 0.6).sin()], 2.0)
        })
        .collect();
    line(BLACK, fitted(&points))
}

/// How far `line` is from the height `y` at most between `from` and `to`.
fn off_height(line: &Line, y: f64, [from, to]: [f64; 2]) -> f64 {
    (places(line).iter())
        .filter(|knot| (from..=to).contains(&knot.at[0]))
        .map(|knot| (knot.at[1] - y).abs())
        .fold(0.0, f64::max)
}

#[test]
fn a_rough_line_is_smoothed_under_the_tip_and_a_short_one_goes() {
    let here = Cell::new(0, 0, 0);
    let mut page = Page::new();
    page.put(&here, rough(250.0, 2.0));
    let was = all(&page)[0].1.clone();
    let smooth = Mend::Simplify {
        level: 2,
        short: false,
    };
    mended(&mut page, &here, HERE, 50.0, &smooth);
    let is = all(&page)[0].1.clone();
    assert!(off_height(&is, 250.0, [240.0, 260.0]) < 0.8);
    assert!(off_height(&is, 250.0, [100.0, 150.0]) > 1.8);
    let far = |piece: &Piece| off(&room(piece), HERE) > 75.0;
    let kept: Vec<Piece> = is.pieces().collect();
    assert!(was.pieces().filter(far).all(|piece| kept.contains(&piece)));
    assert_eq!(is.knots[0], was.knots[0]);
    assert!(is.knots.len() < was.knots.len());
    for _ in 0..3 {
        mended(&mut page, &here, HERE, 50.0, &smooth);
    }
    assert!(off_height(&all(&page)[0].1, 250.0, [240.0, 260.0]) < 0.3);

    let short = corners(&[
        Knot::new([230.0, 230.0], 2.0),
        Knot::new([260.0, 232.0], 2.0),
    ]);
    page.put(&here, line(BLACK, short));
    mended(&mut page, &here, HERE, 50.0, &smooth);
    assert_eq!(all(&page).len(), 2);
    let short = Mend::Simplify {
        level: 2,
        short: true,
    };
    mended(&mut page, &here, HERE, 50.0, &short);
    assert_eq!(all(&page).len(), 1, "the long one is left");
}

#[test]
fn a_straight_line_stays_as_it_is_under_simplify() {
    let here = Cell::new(0, 0, 0);
    let mut page = Page::new();
    let points: Vec<Knot> = (0..=100)
        .map(|at| Knot::new([20.0 + 4.6 * f64::from(at), 250.0], 2.0))
        .collect();
    page.put(&here, line(BLACK, fitted(&points)));
    let was = all(&page);
    let smooth = Mend::Simplify {
        level: 5,
        short: false,
    };
    for at in [20.0, 100.0, 250.0] {
        let cut = mended(&mut page, &here, [at, 250.0], 50.0, &smooth);
        assert!(cut.gone.is_empty(), "{at}");
    }
    assert!(all(&page) == was);
}

/// Pulled at one place the line goes there, and keeps what is past the
/// range.
#[test]
fn a_line_is_pulled_to_where_the_hand_is() {
    let here = Cell::new(0, 0, 0);
    let mut page = Page::new();
    page.put(&here, bow(4.0));
    let was = all(&page)[0].1.clone();
    let pinch = |range: f64, hold: Hold, by: [f64; 2]| {
        let mut missed = Cut::default();
        let pinch = Pinch::new(
            &page.world,
            page.layer,
            &here,
            HERE,
            [12.0, 1.0],
            &mut missed,
        )
        .unwrap();
        pinch.pulled(by, range, 2, hold, false)
    };
    let cut = pinch(60.0, Hold::Both, [10.0, -40.0]);
    let (_, is) = &cut.left[0];
    assert!(is.is_whole() && is.order == was.order);
    assert!(
        there(is, [260.0, 210.0]).0 < 0.3,
        "{:?}",
        there(is, [260.0, 210.0])
    );
    let kept: Vec<Piece> = is.pieces().collect();
    let far = |piece: &Piece| (piece.iter()).all(|knot| (knot.at[0] - 250.0).abs() > 64.0);
    assert!(was.pieces().filter(far).count() > 2);
    assert!(was.pieces().filter(far).all(|piece| kept.contains(&piece)));
    // Nothing has a kink: it was smooth, and the pull is.
    assert!(is.knots.len() < was.knots.len() + 60, "{}", is.knots.len());

    // With a range past its ends they stay, go too, or only one does.
    let ends = |cut: &Cut| {
        let line = &cut.left[0].1;
        [line.knots[0].at, line.knots[line.knots.len() - 1].at]
    };
    let [a, b] = [was.knots[0].at, was.knots[was.knots.len() - 1].at];
    let by = [0.0, -30.0];
    let [c, d] = ends(&pinch(2000.0, Hold::Both, by));
    assert!(apart(a, c) < 1e-3 && apart(b, d) < 1e-3);
    let [c, d] = ends(&pinch(2000.0, Hold::Neither, by));
    assert!(apart(a, c) > 20.0 && apart(b, d) > 20.0);
    assert!(pinch(60.0, Hold::Both, [0.0; 2]).gone.is_empty());
}

fn straight(from: [f64; 2], to: [f64; 2]) -> Line {
    line(BLACK, corners(&[Knot::new(from, 2.0), Knot::new(to, 2.0)]))
}

#[test]
fn the_two_nearest_ends_are_joined() {
    let here = Cell::new(0, 0, 0);
    // Whichever way each of them was drawn.
    for (a_back, b_back) in [(false, false), (true, false), (false, true), (true, true)] {
        let mut page = Page::new();
        let put = |page: &mut Page, from: [f64; 2], to: [f64; 2], back: bool| {
            let (from, to) = if back { (to, from) } else { (from, to) };
            page.put(&here, straight(from, to));
        };
        put(&mut page, [50.0, 250.0], [240.0, 250.0], a_back);
        put(&mut page, [262.0, 254.0], [450.0, 254.0], b_back);
        put(&mut page, [250.0, 290.0], [250.0, 450.0], false);
        let others = all(&page)[2].clone();
        let order = all(&page)[0].1.order;
        mended(&mut page, &here, HERE, 50.0, &Mend::Connect { only: None });
        let now = all(&page);
        assert_eq!(now.len(), 2);
        assert!(now.contains(&others));
        let joined = now.iter().find(|(_, line)| line.order == order).unwrap();
        assert!(there(&joined.1, [251.0, 252.0]).0 < 0.1);
        assert!(there(&joined.1, [60.0, 250.0]).0 < 0.1);
        assert!(there(&joined.1, [440.0, 254.0]).0 < 0.1);
        // The third one is joined by going over it again, to the nearest.
        mended(
            &mut page,
            &here,
            [250.0, 290.0],
            20.0,
            &Mend::Connect { only: None },
        );
        assert_eq!(all(&page).len(), 2, "one end alone joins nothing");
        while let Some(mut edit) = page.done.pop() {
            edit.revert(&mut page.arena).unwrap();
        }
        page.follow();
        assert_eq!(all(&page).len(), 0);
    }
}

/// Two lines that come to a point are as thick where they are joined as
/// they are beside it.
#[test]
fn pointed_ends_are_filled_up_where_they_are_joined() {
    let here = Cell::new(0, 0, 0);
    let mut page = Page::new();
    let pointed = |from: f64, to: f64| {
        let points: Vec<Knot> = (0..=100)
            .map(|at| {
                let t = f64::from(at) / 100.0;
                let wide = (t.min(1.0 - t) * 12.0).min(1.0) * 4.0;
                Knot::new([from + (to - from) * t, 250.0], wide)
            })
            .collect();
        line(BLACK, fitted(&points))
    };
    page.put(&here, pointed(40.0, 240.0));
    page.put(&here, pointed(260.0, 460.0));
    mended(&mut page, &here, HERE, 50.0, &Mend::Connect { only: None });
    let is = all(&page)[0].1.clone();
    for x in [225.0, 240.0, 250.0, 260.0, 275.0] {
        let (away, wide) = there(&is, [x, 250.0]);
        assert!(away < 0.1 && (wide - 8.0).abs() < 0.3, "{x}: {away} {wide}");
    }
    assert!(
        there(&is, [41.0, 250.0]).1 < 2.0,
        "the other end stays pointed"
    );
}

/// Lines with a brush, and lines from other depths, become one of several
/// parts.
#[test]
fn lines_with_a_brush_are_joined_as_parts_of_one() {
    let here = Cell::new(0, 0, 0);
    let deep = here.below(8);
    let mut page = Page::new();
    page.put(&here, straight([-400.0, 0.0], [-2.0, -2.0]));
    page.put(&deep, straight([300.0, 300.0], [500.0, 900.0]));
    let none = Mend::Connect { only: None };
    mended(&mut page, &here, [0.0; 2], 20.0, &none);
    let now = all(&page);
    assert_eq!((now.len(), strokes(&page).len()), (2, 1));
    assert_eq!((now[0].1.part, now[1].1.part), (1, 2));
    let map = now[0].0.map(&now[1].0).unwrap();
    let (end, start) = (now[0].1.knots.last().unwrap(), now[1].1.knots[0]);
    assert!(apart(map.at(end.at), start.at) < 1e-2);

    // And a third one that comes to the other end.
    page.put(&deep, straight([520.0, 900.0], [900.0, 900.0]));
    mended(&mut page, &deep, [510.0, 900.0], 30.0, &none);
    assert_eq!((all(&page).len(), strokes(&page).len()), (3, 1));
}

/// Goes up from one place of the line at y = 250 and back to it at another.
fn detour(from: f64, to: f64, high: f64) -> Arc<Vec<[f64; 2]>> {
    Arc::new(
        (0..=40)
            .map(|at| {
                let t = f64::from(at) / 40.0;
                let up = (t * std::f64::consts::PI).sin() * high;
                [from + (to - from) * t, 250.0 - up]
            })
            .collect(),
    )
}

#[test]
fn a_line_goes_where_it_is_drawn_again() {
    let here = Cell::new(0, 0, 0);
    for (from, to) in [(150.0, 350.0), (350.0, 150.0)] {
        for free in [false, true] {
            let mut page = Page::new();
            page.put(&here, straight([50.0, 250.0], [450.0, 250.0]));
            let path = detour(from, to, 80.0);
            let redraw = Mend::Redraw {
                path: Arc::clone(&path),
                calm: 0.5,
                free,
            };
            mended(&mut page, &here, [from, 250.0], 12.0, &redraw);
            let now = all(&page);
            assert_eq!(now.len(), 1);
            let is = &now[0].1;
            assert!(there(is, [250.0, 170.0]).0 < 0.5);
            assert!(there(is, [250.0, 250.0]).0 > 30.0, "the old way is gone");
            // The one end stays, and the other where the way came back.
            let (stays, goes) = if from < to {
                (60.0, 440.0)
            } else {
                (440.0, 60.0)
            };
            assert!(there(is, [stays, 250.0]).0 < 0.1);
            assert_eq!(there(is, [goes, 250.0]).0 > 50.0, free);
            let most = places(is)
                .iter()
                .map(|knot| knot.radius)
                .fold(0.0, f64::max);
            assert!((most - 2.0).abs() < 0.01);
            assert!(is.knots.len() < 60, "{}", is.knots.len());
        }
    }
}

/// A way that does not come back leads the line on past its end.
#[test]
fn a_line_is_drawn_on_past_its_end() {
    let here = Cell::new(0, 0, 0);
    let mut page = Page::new();
    page.put(&here, straight([50.0, 250.0], [250.0, 250.0]));
    let path = (0..=20).map(|at| [200.0 + 10.0 * f64::from(at), 252.0 + f64::from(at) * 2.0]);
    let redraw = Mend::Redraw {
        path: Arc::new(path.collect()),
        calm: 0.0,
        free: false,
    };
    mended(&mut page, &here, [200.0, 252.0], 12.0, &redraw);
    let is = all(&page)[0].1.clone();
    assert!(apart(is.knots[is.knots.len() - 1].at, [400.0, 292.0]) < 0.1);
    assert!(
        there(&is, [200.0, 250.0]).0 < 0.3,
        "it leaves from the line"
    );
    assert!(there(&is, [60.0, 250.0]).0 < 0.1);
}

#[test]
fn a_line_is_split_in_two() {
    let here = Cell::new(0, 0, 0);
    let mut page = Page::new();
    page.put(&here, bow(4.0));
    page.put(&here, straight([50.0, 400.0], [450.0, 400.0]));
    mended(&mut page, &here, HERE, 12.0, &Mend::Split);
    let now = all(&page);
    assert_eq!((now.len(), strokes(&page).len()), (3, 3));
    let [a, b] = [&now[0].1, &now[1].1];
    assert_eq!(a.knots[a.knots.len() - 1], b.knots[0]);
    assert!(apart(b.knots[0].at, HERE) < 0.1);
    // At its end and beside it there is nothing to split.
    for at in [[20.0, now[0].1.knots[0].at[1]], [250.0, 300.0]] {
        let cut = mended(&mut page, &here, at, 12.0, &Mend::Split);
        assert!(cut.gone.is_empty(), "{at:?}");
    }
}

/// Two straight stretches with a corner between them, each of three curves.
fn bent_line() -> Line {
    let points = [
        [50.0, 250.0],
        [100.0, 250.0],
        [150.0, 250.0],
        [250.0, 250.0],
        [250.0, 300.0],
        [250.0, 350.0],
        [250.0, 450.0],
    ];
    line(BLACK, corners(&points.map(|at| Knot::new(at, 2.0))))
}

/// A corner that is beside what is pulled stays a corner.
#[test]
fn a_corner_stays_sharp_beside_a_pull() {
    let here = Cell::new(0, 0, 0);
    let mut page = Page::new();
    page.put(&here, bent_line());
    let mut missed = Cut::default();
    let pinch = Pinch::new(
        &page.world,
        page.layer,
        &here,
        [200.0, 250.0],
        [12.0, 1.0],
        &mut missed,
    );
    let cut = pinch
        .unwrap()
        .pulled([0.0, -20.0], 50.0, 1, Hold::Both, false);
    let is = &cut.left[0].1;
    assert!(there(is, [200.0, 230.0]).0 < 0.3);
    assert!(there(is, [250.0, 250.0]).0 < 1e-3);
    let close: Vec<[f64; 2]> = (places(is).iter())
        .map(|knot| knot.at)
        .filter(|at| apart(*at, [250.0, 250.0]) < 8.0)
        .collect();
    assert!(close.iter().all(|at| at[0] < 250.01 && at[1] > 248.0));
    // Nothing of it is cut off.
    assert!(close.iter().any(|at| at[1] > 255.0));
}

fn grip(page: &Page, cell: &Cell, at: [f64; 2]) -> Option<Grip> {
    let mut missed = Cut::default();
    Grip::new(&page.world, page.layer, cell, at, [12.0, 1.0], &mut missed)
}

fn seen(page: &Page, at: [f64; 2]) -> Vec<Point> {
    let all = [-1e4, -1e4, 1e4, 1e4];
    points(&page.world, page.layer, &Cell::new(0, 0, 0), at, 20.0, all)
}

#[test]
fn a_control_point_is_moved_between_the_ones_beside_it() {
    let here = Cell::new(0, 0, 0);
    let mut page = Page::new();
    page.put(&here, bow(4.0));
    let was = all(&page)[0].1.clone();
    let points = seen(&page, HERE);
    assert_eq!(points.len(), was.knots.len() / 2 + 1);
    assert!(points.iter().all(|point| !point.corner));
    assert!(seen(&page, [250.0, 400.0]).is_empty());

    let on = points.len() / 2;
    let (before, at, after) = (points[on - 1].at, points[on].at, points[on + 1].at);
    let held = grip(&page, &here, [at[0] + 3.0, at[1] + 3.0]).unwrap();
    let cut = held.shaped(Shape::Move([5.0, -30.0]));
    let is = &cut.left[0].1;
    let to = [at[0] + 5.0, at[1] - 30.0];
    assert!(
        is.knots
            .iter()
            .step_by(2)
            .any(|knot| apart(knot.at, to) < 0.01)
    );
    for stays in [before, after] {
        let knots = is.knots.iter().step_by(2);
        assert!(
            knots.clone().any(|knot| apart(knot.at, stays) < 0.01),
            "{stays:?}"
        );
    }
    // All the curves past them stay.
    let kept: Vec<Piece> = is.pieces().collect();
    let past: Vec<Piece> = (was.pieces().enumerate())
        .filter(|(at, _)| at + 2 < on || *at > on + 1)
        .map(|(_, piece)| piece)
        .collect();
    assert!(past.iter().all(|piece| kept.contains(piece)));
    assert!(held.shaped(Shape::Move([0.0; 2])).gone.is_empty());

    // An end goes wherever it is taken to.
    let end = was.knots[0].at;
    let held = grip(&page, &here, end).unwrap();
    let cut = held.shaped(Shape::Move([-20.0, 10.0]));
    let to = [end[0] - 20.0, end[1] + 10.0];
    assert!(apart(cut.left[0].1.knots[0].at, to) < 0.01);
    assert!(held.end(&cut).is_some_and(|at| apart(at, to) < 0.01));
}

/// Points close to the one that is moved come along, up to a corner, so
/// that a second pull does not make a spike.
#[test]
fn a_control_point_takes_the_ones_close_to_it_along() {
    let here = Cell::new(0, 0, 0);
    let mut page = Page::new();
    let close: Vec<Knot> = (0..=40)
        .map(|at| Knot::new([150.0 + 5.0 * f64::from(at), 250.0], 2.0))
        .collect();
    page.put(&here, line(BLACK, corners(&close)));
    let cut = grip(&page, &here, HERE)
        .unwrap()
        .shaped(Shape::Move([0.0, -20.0]));
    let is = &cut.left[0].1;
    assert!(there(is, [250.0, 230.0]).0 < 0.01);
    for x in [237.5, 262.5] {
        assert!(there(is, [x, 240.0]).0 < 1.0, "{x}");
    }
    for x in [160.0, 224.0, 276.0, 340.0] {
        assert!(there(is, [x, 250.0]).0 < 0.01, "{x}");
    }

    // The corner beside it stays where it is.
    let mut page = Page::new();
    let mut points = close;
    points.truncate(23);
    points.extend((1..=20).map(|at| Knot::new([260.0, 250.0 + 5.0 * f64::from(at)], 2.0)));
    page.put(&here, line(BLACK, corners(&points)));
    let cut = grip(&page, &here, HERE)
        .unwrap()
        .shaped(Shape::Move([0.0, -20.0]));
    let is = &cut.left[0].1;
    assert!(there(is, [260.0, 250.0]).0 < 0.01 && there(is, [260.0, 262.0]).0 < 0.01);
}

#[test]
fn a_control_point_makes_the_line_wider_or_paler_there() {
    let here = Cell::new(0, 0, 0);
    let mut page = Page::new();
    page.put(&here, bow(4.0));
    let points = seen(&page, HERE);
    let at = points[points.len() / 2].at;
    let held = grip(&page, &here, at).unwrap();
    let wide = held.shaped(Shape::Width(3.0));
    assert!((there(&wide.left[0].1, at).1 - 12.0).abs() < 0.01);
    assert!((there(&wide.left[0].1, points[1].at).1 - 4.0).abs() < 0.01);
    let pale = held.shaped(Shape::Opacity(0.5));
    let least = (pale.left[0].1.knots.iter()).fold(1.0_f32, |least, knot| least.min(knot.strength));
    assert!((least - 0.5).abs() < 0.01);
}

#[test]
fn control_points_come_and_go_and_turn_into_corners() {
    let here = Cell::new(0, 0, 0);
    let mut page = Page::new();
    page.put(&here, bow(4.0));
    let was = all(&page)[0].1.clone();
    let count = |page: &Page| all(page)[0].1.knots.len() / 2 + 1;
    let first = count(&page);

    // One more, and the line goes as it went.
    let at = along(&was.pieces().nth(3).unwrap(), 0.4).at;
    let click = |page: &mut Page, at: [f64; 2], click: Click| {
        mended(page, &here, at, 12.0, &Mend::Point(click))
    };
    click(&mut page, at, Click::Add);
    assert_eq!(count(&page), first + 1);
    let is = all(&page)[0].1.clone();
    assert!(places(&was).iter().all(|knot| there(&is, knot.at).0 < 0.01));
    let near = |page: &Page| {
        let off = |point: &Point| apart(point.at, at);
        let points = seen(page, at);
        (points.into_iter().min_by(|a, b| off(a).total_cmp(&off(b)))).unwrap()
    };
    let asked = at;
    let at = near(&page).at;
    assert!(apart(at, asked) < 0.1, "{at:?} {asked:?}");

    // And goes.
    click(&mut page, at, Click::Delete);
    assert_eq!(count(&page), first);
    assert!(
        seen(&page, at)
            .iter()
            .all(|point| apart(point.at, at) > 0.01)
    );

    // One of a half circle becomes a corner, and smooth again, each with
    // as many points as before.
    let mut page = Page::new();
    let round: Vec<Knot> = (0..=100)
        .map(|at| {
            let turn = f64::from(at) * 0.01 * std::f64::consts::PI;
            Knot::new(
                [250.0 - 150.0 * turn.cos(), 350.0 - 150.0 * turn.sin()],
                2.0,
            )
        })
        .collect();
    page.put(&here, line(BLACK, fitted(&round)));
    let was = all(&page)[0].1.clone();
    let on = was.knots[was.knots.len() / 4 * 2].at;
    for turned in [true, false, true, false] {
        click(&mut page, on, Click::Corner);
        let points = seen(&page, on);
        let point = points.iter().find(|point| apart(point.at, on) < 0.01);
        assert_eq!(point.unwrap().corner, turned);
        let is = all(&page)[0].1.clone();
        assert_eq!(is.knots.len(), was.knots.len());
        let off = (places(&is).iter()).fold(0.0, |off, knot| f64::max(off, there(&was, knot.at).0));
        assert!(off < 8.0, "{off}");
    }

    // A sharp corner gets round, an end that goes makes it shorter, and
    // a line of one curve stays.
    let mut page = Page::new();
    page.put(&here, bent_line());
    let sharp = [250.0, 250.0];
    assert!(
        seen(&page, sharp)
            .iter()
            .any(|point| point.at == sharp && point.corner)
    );
    click(&mut page, sharp, Click::Corner);
    assert!(
        seen(&page, sharp)
            .iter()
            .all(|point| !point.corner || point.at != sharp)
    );
    let many = count(&page);
    click(&mut page, [50.0, 250.0], Click::Delete);
    assert_eq!(count(&page), many - 1);
    assert_eq!(all(&page)[0].1.knots[0].at, [100.0, 250.0]);
    for _ in 0..20 {
        let end = all(&page)[0].1.knots[0].at;
        click(&mut page, end, Click::Delete);
    }
    assert_eq!(count(&page), 2);
}
