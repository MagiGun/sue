use super::*;

fn block(source: u32, height: f32, opacity: f32) -> Block {
    Block::new(source, height, opacity)
}

#[test]
fn repeated_faces_do_not_hide_the_other_caster_or_dark_their_own_surface() {
    let mut cell = Cell::CLEAR;
    assert_eq!(cell.blocked(EMPTY, -1e20), 0.);
    for entry in [
        block(1, 9., 0.5),
        block(2, 7., 0.75),
        block(1, 8., 0.5),
        block(1, 12., 0.5),
        block(3, 50., 0.),
        block(4, f32::INFINITY, 1.),
    ] {
        cell.put(entry);
    }
    assert_eq!(cell.0.map(Block::source), [1, 2, EMPTY]);
    assert_eq!(cell.blocked(1, 8.), 0.);
    assert_eq!(cell.blocked(1, 6.), 0.75);
    assert_eq!(cell.blocked(2, 6.), 0.5);
    assert_eq!(cell.blocked(EMPTY, 6.), 0.875);
    cell.put(block(2, 15., 0.25));
    assert_eq!(cell.0.map(Block::source), [2, 1, EMPTY]);
    cell.put(block(3, 14., 1.));
    assert_eq!(cell.0.map(Block::source), [2, 3, 1]);
    assert_eq!(cell.blocked(2, 14.), 0.);
    assert_eq!(cell.blocked(2, 13.), 1.);
}

#[test]
fn translucent_foreground_cels_keep_a_solid_deeper_caster_in_both_orders() {
    let faint = 1. / 255.;
    let blocks = [
        block(7, 1., 1.),
        block(1, 7., faint),
        block(2, 6., faint),
        block(3, 5., faint),
        block(4, 4., faint),
        block(9, -1., 1.),
    ];
    for reverse in [true, false] {
        for i in 0..blocks.len() {
            let mut input = blocks;
            input.rotate_left(i);
            if reverse {
                input.reverse();
            }
            let mut cell = Cell::CLEAR;
            for point in input {
                cell.put(point);
            }
            assert_eq!(cell.blocked(EMPTY, 0.), 1.);
            assert_eq!(cell.blocked(1, 0.), 1.);
            let nearly_clear = 1. - (1. - faint) * (1. - faint);
            assert!((cell.blocked(EMPTY, 2.) - nearly_clear).abs() < 1e-6);
            assert!((cell.blocked(7, 0.) - nearly_clear).abs() < 1e-6);
        }
    }
}

#[test]
fn all_alpha_bytes_fit_with_stable_sources_and_a_promoted_member_counts_once() {
    assert_eq!(size_of::<Cell>(), 24);
    for byte in 0..=255 {
        let mut cell = Cell::CLEAR;
        let alpha = byte as f32 / 255.;
        cell.put(block(EMPTY - 1, 1., alpha));
        assert!((cell.blocked(EMPTY, 0.) - alpha).abs() < 1e-6);
        assert_eq!(cell.blocked(EMPTY - 1, 0.), 0.);
    }
    let mut cell = Cell::CLEAR;
    for entry in [
        block(1, 10., 0.5),
        block(2, 8., 0.25),
        block(3, 4., 1.),
        block(3, 12., 0.5),
        block(3, 11., 1.),
    ] {
        cell.put(entry);
    }
    assert_eq!(cell.0.map(Block::source), [3, 1, 2]);
    assert_eq!(cell.blocked(EMPTY, 0.), 0.8125);
    assert_eq!(cell.blocked(3, 0.), 0.625);
}

#[test]
fn filtering_compares_each_depth_before_mixing_coverage() {
    let mut map = Map {
        axes: Axes::new([0., 0., 1.]),
        origin: [0.; 2],
        cell: 0.01,
        size: [2; 2],
        cells: vec![Cell::CLEAR; 4],
        extra: overlap::Overlap::default(),
        radius: 0.,
        darken: [1.; 3],
        slopes: Vec::new(),
    };
    map.cells[0].put(block(1, 1e12, 1.));
    map.cells[1].put(block(2, -1., 1.));
    assert_eq!(map.tap(0.5, 0.5, 0., EMPTY, [0.; 2]), 0.25);
    assert_eq!(map.tap(0.5, 0.5, 0., 1, [0.; 2]), 0.);
    assert_eq!(map.tap(0.5, 0.5, -2., EMPTY, [0.; 2]), 0.5);
    assert_eq!(map.tap(1., 1., -2., EMPTY, [0.; 2]), 0.);
    assert_eq!(map.tap(-1., 0., 0., EMPTY, [0.; 2]), 0.);
    assert_eq!(map.tap(2., 0., 0., EMPTY, [0.; 2]), 0.);
    // A far silhouette in one cell must not bias an unrelated contact.
    map.cells[3].put(block(3, 0.01, 1.));
    let mut white = [255.; 3];
    map.shade([-0.01, 0.01, 0.], EMPTY, &mut white, || [0.; 2]);
    assert_eq!(white, [0.; 3]);
}

#[test]
fn all_four_bilinear_comparisons_follow_the_receiving_plane() {
    // Receiver z = 2*x - y at both the sample and the four cell centers.
    // A parallel blocker lies strictly on one side of the entire receiver.
    for (gap, expected) in [(-0.125, 0.), (0.125, 1.)] {
        let mut map = Map {
            axes: Axes::new([0., 0., 1.]),
            origin: [0.; 2],
            cell: 1.,
            size: [2; 2],
            cells: vec![Cell::CLEAR; 4],
            extra: overlap::Overlap::default(),
            radius: 0.,
            darken: [1.; 3],
            slopes: Vec::new(),
        };
        for (cell, height) in map.cells.iter_mut().zip([0., 2., -1., 1.]) {
            cell.put(block(1, height + gap, 1.));
        }
        let slope = [2., -1.];
        assert_eq!(map.tap(0.375, 0.625, 0.125, EMPTY, slope), expected);
        assert_eq!(map.tap(0.375, 0.625, 0.125, 1, slope), 0.);
    }
}

#[test]
fn empty_or_extreme_bounds_cannot_allocate_a_canvas_sized_map() {
    let mut bounds = cast::Bounds::default();
    assert!(bounds.fit(FINAL).is_none());
    bounds.include([[0.; 3]; 3]);
    assert!(bounds.fit(FINAL).is_none());
    bounds.include([[-1e22, 1e22, 0.], [1e22, 1e22, 0.], [1e22, -1e22, 0.]]);
    for (side, bytes) in [(FINAL, 14_155_776), (PREVIEW, 1_572_864)] {
        let (_, _, size) = bounds.fit(side).unwrap();
        assert_eq!(size, [side; 2]);
        assert!(size[0] * size[1] * size_of::<Cell>() <= bytes);
    }
    bounds.include([[f32::MAX; 3], [f32::MIN; 3], [0.; 3]]);
    assert!(bounds.fit(FINAL).is_none());
}

#[test]
fn receiver_reconstruction_uses_axial_depth_at_every_preview_step() {
    for shrink in [1, 2, 7] {
        let view = crate::three::View3D {
            yaw: -32.,
            pitch: 17.,
            pan: [0.7, -0.29],
            travel: 0.3,
            manga: 0.6,
            shrink,
            ..crate::three::world::home()
        };
        let camera = Camera::new(&view, [719, 401], super::super::FRAME);
        for point in [[1., 0.8, -2.], [-0.7, -1., 0.3], [0.; 3]] {
            let screen = camera.project(point).unwrap();
            let recovered = surface(&camera, screen, camera.see(point).1[2]);
            for (actual, expected) in recovered.into_iter().zip(point) {
                assert!((actual - expected).abs() < 0.00001);
            }
        }
    }
}
