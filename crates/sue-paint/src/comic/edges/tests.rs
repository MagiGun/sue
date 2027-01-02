use super::*;

fn rect(x: f32, y: f32, w: f32, h: f32) -> Panel {
    vec![[x, y], [x + w, y], [x + w, y + h], [x, y + h]]
}

fn group(num: u128, panels: Vec<Panel>) -> Group {
    Group::new(EntityId::from_u128(num), panels)
}

fn row() -> Vec<Group> {
    vec![
        group(1, vec![rect(5., 0., 90., 120.), rect(5., 135., 90., 100.)]),
        group(2, vec![rect(105., 0., 105., 120.)]),
        group(3, vec![rect(105., 135., 105., 100.)]),
    ]
}

fn right(panels: &[Group]) -> Edge {
    sides(&panels[0].base[0]).nth(1).unwrap()
}

fn right_drag(mode: u8, by: f32) -> Boundary {
    let groups = row();
    let edge = right(&groups);
    let at = edge.middle();
    let mut edit = Boundary::begin(groups, 0, Grip::Edge(edge), at, mode, [240, 240], 8.).unwrap();
    edit.drag(at + vec2(by, 14.), false);
    edit
}

#[test]
fn alignment_modes_distinguish_a_row_from_the_whole_page() {
    let all = right_drag(1, 20.);
    assert_eq!(all.groups.len(), 3);
    assert_eq!(all.outlines().len(), 4);
    assert_eq!(bounds(&all.groups[0].now[0]), [5., 0., 115., 120.]);
    assert_eq!(bounds(&all.groups[0].now[1]), [5., 135., 115., 235.]);
    assert_eq!(bounds(&all.groups[1].now[0]), [125., 0., 210., 120.]);
    assert_eq!(bounds(&all.groups[2].now[0]), [125., 135., 210., 235.]);
    let adjacent = right_drag(2, -10.);
    assert_eq!(adjacent.groups.len(), 2);
    assert_eq!(adjacent.groups[0].now[1], adjacent.groups[0].base[1]);
    assert_eq!(bounds(&adjacent.groups[1].now[0])[0], 95.);
    let free = right_drag(0, -10.);
    assert_eq!(free.groups.len(), 1);
    assert_eq!(free.outlines().len(), 1);
    assert_eq!(bounds(&free.groups[0].now[0])[2], 85.);
}

#[test]
fn an_impossible_drag_stops_before_collapse_and_preserves_the_gap() {
    let mut edit = right_drag(1, 200.);
    let l = bounds(&edit.groups[0].now[0]);
    let r = bounds(&edit.groups[1].now[0]);
    assert!(r[0] > 208. && r[0] <= 209.5);
    assert!((r[0] - l[2] - 10.).abs() < 0.001);
    edit.drag(edit.start, false);
    assert!(edit.groups.iter().all(|g| g.now == g.base));
}

#[test]
fn dragging_a_diagonal_side_measures_normal_distance_regardless_of_winding() {
    let left = vec![[0., 0.], [80., 0.], [120., 100.], [0., 100.]];
    let right = vec![[90., 0.], [130., 100.], [240., 100.], [240., 0.]];
    let edge = sides(&left).nth(1).unwrap();
    let start = edge.middle();
    let gap = edge
        .relative(sides(&right).next().unwrap())
        .unwrap()
        .distance;
    let mut edit = Boundary::begin(
        vec![group(1, vec![left, right])],
        0,
        Grip::Edge(edge),
        start,
        1,
        [240, 120],
        8.,
    )
    .unwrap();
    edit.drag(start + edge.out * 16., false);
    let a = sides(&edit.groups[0].now[0]).nth(1).unwrap();
    let b = sides(&edit.groups[0].now[1]).next().unwrap();
    assert!((a.relative(b).unwrap().distance - gap).abs() < 0.001);
    assert!((edge.relative(a).unwrap().distance - 16.).abs() < 0.001);
    assert_eq!(bounds(&edit.groups[0].now[0])[1], 0.);
}

#[test]
fn triangle_closes_just_one_gutter_and_rejects_a_slip() {
    let groups = row();
    let edge = right(&groups);
    let start = edge.middle() - edge.out * 21.5;
    assert!(matches!(
        hit(&groups[0].base[0], start, 10., [240, 240]),
        Some(Grip::Extend(_))
    ));
    let mut edit =
        Boundary::begin(groups, 0, Grip::Extend(edge), start, 1, [240, 240], 10.).unwrap();
    assert_eq!(edit.outlines().len(), 1);
    assert_eq!(bounds(&edit.groups[0].now[0])[2], 105.);
    edit.drag(start + vec2(0., 16.), false);
    assert_eq!(edit.groups[0].now, edit.groups[0].base);
    let mut groups = row();
    groups.truncate(1);
    let edit = Boundary::begin(groups, 0, Grip::Extend(edge), start, 1, [240, 240], 10.).unwrap();
    assert_eq!(bounds(&edit.groups[0].now[0])[2], 240.);
}

#[test]
fn box_and_turn_do_not_destroy_a_curve_or_shift_the_fixed_corner() {
    let shape = rect(10., 10., 60., 40.);
    let scaled = stretch(&shape, pos2(10., 10.), pos2(70., 50.), vec2(30., 6.), true);
    assert_eq!(bounds(&scaled), [10., 10., 100., 70.]);
    let centre = middle(bounds(&shape));
    let turned = rotate(&shape, centre, pos2(40., 0.), pos2(86., 29.), true);
    let target = [20., 0., 60., 60.];
    assert!(
        bounds(&turned)
            .into_iter()
            .zip(target)
            .all(|(a, b)| (a - b).abs() < 0.001)
    );
}

/// The many points a curved cut leaves on one side are no handles; the
/// corners and the straight sides of both halves still are.
#[test]
fn a_side_cut_along_a_curve_has_no_handles_of_its_own() {
    let page = rect(20., 20., 560., 400.);
    for clicks in [
        vec![[40., 260.], [160., 190.], [260., 280.], [480., 220.]],
        vec![[-10., 120.], [300., 300.], [610., 90.]],
        vec![
            [30., 180.],
            [180., 290.],
            [300., 130.],
            [420., 300.],
            [570., 160.],
        ],
    ] {
        let path = manga::smooth_open(&clicks, 12);
        for half in manga::divide_along(&page, &path, 8.).unwrap() {
            let corners = corners(&half).map(|i| half[i]).collect::<Panel>();
            assert_eq!(corners.len(), 4, "{corners:?} of {half:?}");
            for reach in [0.5, 4., 9.] {
                let marks = marks_for(&half, reach, [600, 440]);
                let of = |kind: fn(&Grip) -> bool| marks.iter().filter(|m| kind(&m.grip)).count();
                assert_eq!(of(|g| matches!(g, Grip::Edge(_))), 3);
                assert_eq!(of(|g| matches!(g, Grip::Size { .. })), 4);
            }
        }
    }
    // Every click of a jagged line stays a corner, however close.
    let jagged = (0..14).map(|i| [8. + 45. * i as f32, 200. + (i % 2) as f32 * 24.]);
    let path = jagged.collect::<Vec<_>>();
    for half in manga::divide_along(&page, &path, 4.).unwrap() {
        let corners = corners(&half).map(|i| half[i]).collect::<Panel>();
        assert_eq!(corners, half);
    }
}
