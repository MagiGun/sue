use super::super::line::Kind;
use super::super::tests::line;
use super::super::{corners, pick};
use super::*;
use crate::tools::{Tool, Toolbox};

/// A bow that gets wider on the way.
fn bow() -> Line {
    let points: Vec<Knot> = (0..=100)
        .map(|at| {
            let t = f64::from(at) / 100.0;
            Knot::new(
                [60.0 + 380.0 * t, 400.0 - 300.0 * t * (1.0 - t)],
                1.0 + 4.0 * t,
            )
        })
        .collect();
    Line {
        order: 5,
        ..line([0.2, 0.3, 0.4], fitted(&points))
    }
}

fn brush(tool: Tool, key: &str, name: &str) -> Arc<LineBrush> {
    let toolbox = Toolbox::default();
    let sub = toolbox
        .subs(tool)
        .iter()
        .find(|sub| sub.name == name)
        .unwrap();
    let base = engine::builtin(key, &sub.name);
    Arc::new(engine::line_brush(&sub.tip, base.as_ref()))
}

fn placed(lines: Vec<Line>) -> Vec<Placed> {
    let home = Arc::new(Cell::new(3, 1, 2));
    lines
        .into_iter()
        .map(|line| (Arc::clone(&home), Arc::new(line)))
        .collect()
}

#[test]
fn a_line_takes_what_is_asked_and_keeps_the_rest() {
    let eraser = Line {
        kind: Kind::Erase,
        ..bow()
    };
    let shape = Line {
        kind: Kind::Shape,
        knots: corners(
            &[[0.0, 0.0], [90.0, 0.0], [90.0, 90.0], [0.0, 0.0]].map(|at| Knot::new(at, 0.0)),
        ),
        ..bow()
    };
    let lines = placed(vec![bow(), eraser, shape]);
    let restyle = Restyle {
        main: Some([1.0, 0.0, 0.0]),
        opacity: Some(0.25),
        size: Some(Size::Times(2.0)),
        ..Restyle::default()
    };
    let out = restyle.of(&lines);
    assert!(out.iter().zip(&lines).all(|(new, was)| new.0 == *was.0));
    assert!(out[1].1 == *lines[1].1, "what erases stays");
    assert_eq!((out[2].1.color, out[2].1.opacity), ([1.0, 0.0, 0.0], 0.25));
    assert!(out[2].1.knots == lines[2].1.knots);
    for (new, was) in out[0].1.knots.iter().zip(&lines[0].1.knots) {
        assert_eq!((new.at, new.radius), (was.at, was.radius * 2.0));
    }
    // So wide as something is a level further out.
    let wide = Restyle {
        size: Some(Size::Wide(Cell::new(2, 0, 1), 30.0)),
        ..Restyle::default()
    };
    let out = wide.of(&lines);
    assert!((widest(&out[0].1) - 60.0).abs() < 1e-2);
    assert!(
        Restyle::default()
            .of(&lines)
            .iter()
            .zip(&lines)
            .all(|(a, b)| a.1 == *b.1)
    );
}

/// With another brush a line goes the same way and is about as wide, and
/// gets what that brush needs; back with a plain pen it is a plain line.
#[test]
fn another_brush_goes_the_same_way() {
    let lines = placed(vec![bow()]);
    let pencil = Restyle {
        brush: Some(brush(Tool::Pencil, "pencil", "Pencil")),
        ..Restyle::default()
    };
    let out = pencil.of(&lines);
    let new = &out[0].1;
    assert!(new.is_whole() && new.brushed.is_some());
    assert_eq!((new.order, new.color), (5, [0.2, 0.3, 0.4]));
    let way = bow().flattened();
    let near = |knot: &Knot| {
        way.iter()
            .map(|other| (other.at[0] - knot.at[0]).hypot(other.at[1] - knot.at[1]))
            .fold(f64::INFINITY, f64::min)
    };
    for knot in new.flattened() {
        assert!(near(&knot) < 6.0, "{knot:?} {}", near(&knot));
    }
    for (a, b) in [(0, 0), (new.knots.len() - 1, bow().knots.len() - 1)] {
        let (new, was) = (new.knots[a].at, bow().knots[b].at);
        assert!((new[0] - was[0]).hypot(new[1] - was[1]) < 0.3);
    }
    assert!(
        (widest(new) - widest(&bow())).abs() < 0.5,
        "{}",
        widest(new)
    );
    // Wider, the brush reaches as much further.
    let wider = Restyle {
        size: Some(Size::Times(3.0)),
        ..Restyle::default()
    };
    let wide = wider.of(&placed(vec![new.clone()]));
    let reach = |line: &Line| line.brushed.as_ref().unwrap().reach;
    assert!((reach(&wide[0].1) / reach(new) - 3.0).abs() < 2.0 && reach(&wide[0].1) >= reach(new));
    assert!((widest(&wide[0].1) / widest(new) - 3.0).abs() < 1e-2);
    let pen = Restyle {
        brush: Some(brush(Tool::Pen, "pen", "G-pen")),
        ..Restyle::default()
    };
    let back = pen.of(&placed(vec![new.clone()]));
    assert!(back[0].1.brushed.is_none() && back[0].1.is_whole());
    assert!((widest(&back[0].1) - widest(&bow())).abs() < 0.6);
}

/// The parts of a stroke go on from each other as they did.
#[test]
fn parts_of_a_stroke_still_go_on_from_each_other() {
    let pencil = Restyle {
        brush: Some(brush(Tool::Pencil, "pencil", "Pencil")),
        ..Restyle::default()
    };
    let whole = pencil.of(&placed(vec![bow()])).remove(0).1;
    let count = (whole.knots.len() / 2) as f64;
    let mut parts: Vec<Line> = [(0.0, count * 0.4), (count * 0.4, count)]
        .iter()
        .map(|(from, to)| super::super::cut::stretch(&whole, *from, *to).unwrap())
        .collect();
    for (at, part) in parts.iter_mut().enumerate() {
        (part.order, part.part) = (100 + at as i64, at as u32 + 1);
    }
    let first = Arc::make_mut(parts[0].brushed.as_mut().unwrap());
    first.goes_on = true;
    let before = |line: &Line| line.brushed.as_ref().unwrap().before;
    let was = before(&parts[1]);
    let wider = Restyle {
        size: Some(Size::Times(2.0)),
        ..Restyle::default()
    };
    let parts = placed(parts);
    let out = wider.of(&parts);
    let now = before(&out[1].1);
    assert!(
        now.dabs < was.dabs && now.dabs > was.dabs / 4,
        "{now:?} {was:?}"
    );
    assert_eq!(before(&out[0].1), before(&parts[0].1));
    let mut moved = out;
    pick::number(&mut moved, Line::ROOM);
    assert_eq!(moved[1].1.stroke(), moved[0].1.stroke());
}
