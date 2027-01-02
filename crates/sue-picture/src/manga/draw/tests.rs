use super::*;
use crate::manga::{bubbles, rectangle, smooth_closed, tail};

fn line(width: f32, edge: f32) -> Style {
    Style {
        width,
        color: [0; 3],
        edge,
    }
}

/// A concave curve that leaves the page, a concave polygon and a
/// rectangle, all over each other.
fn panels() -> [Panel; 3] {
    let clicks = [
        [-4.75, 5.5],
        [30.5, 1.5],
        [8.75, 15.0],
        [35.0, 37.4],
        [4.0, 25.0],
    ];
    [
        smooth_closed(&clicks, 16),
        vec![
            [7.5, 1.5],
            [34.5, 1.5],
            [34.5, 30.0],
            [24.0, 8.0],
            [11.0, 23.0],
        ],
        rectangle([2.0, 16.5], [5.0, 21.5]),
    ]
}

/// Every kind of balloon and tail, some across the edges of the page.
fn shapes() -> Vec<Shape> {
    let mut shapes = vec![
        Shape::Ellipse([4.0, 6.0, 90.0, 60.0]),
        Shape::Rounded([-12.0, 70.0, 50.0, 110.0]),
        Shape::Cloud([100.0, 8.0, 190.0, 72.0]),
        Shape::Flash([60.0, 64.0, 140.0, 150.0]),
        tail([40.0, 50.0], [70.0, 130.0], 18.0),
        Shape::Drawn(smooth_closed(
            &[[130.0, 90.0], [230.0, 84.0], [160.0, 110.0], [215.0, 156.0]],
            10,
        )),
    ];
    shapes.extend(bubbles([100.0, 8.0, 190.0, 72.0], [150.0, 140.0]));
    shapes
}

#[test]
fn distances_row_by_row_are_those_of_each_point() {
    let panels = panels();
    for border in [0.0, 1.5, 8.0] {
        let reach = border + 2.0;
        let actual = distances(&panels, [0, 0, 40, 32], reach);
        for (i, &(d, owner)) in actual.iter().enumerate() {
            let p = [(i % 40) as f32 + 0.5, (i / 40) as f32 + 0.5];
            let far = panels.iter().map(|panel| outside(panel, p)).enumerate();
            let (panel, expected) = far.min_by(|a, b| a.1.total_cmp(&b.1)).unwrap();
            assert_eq!(d, expected.clamp(-reach, reach), "{p:?}");
            if d.abs() < reach && d != 0.0 {
                assert_eq!(owner, panel, "{p:?}");
            }
        }
    }
}

#[test]
fn a_frame_folder_has_its_line_and_mask_along_the_same_diagonal() {
    let panels = [vec![[1.0, 1.0], [19.0, 1.0], [1.0, 19.0]]];
    let draw = |width: f32, edge: f32| {
        let frames = Frames {
            panels: &panels,
            styles: &[line(width, edge)],
            paper: None,
        };
        (whole(&frames, [20, 20]), whole(&Cover(frames), [20, 20]))
    };
    let alpha = |ink: &[u8], x: usize, y: usize| ink[(y * 20 + x) * 4 + 3];
    let (ink, hard) = draw(2.0, 0.0);
    assert!(hard.iter().all(|&v| v == 0 || v == 255));
    assert!(ink.iter().all(|&v| v == 0 || v == 255));
    assert_eq!(alpha(&ink, 1, 5), 255);
    assert_eq!(alpha(&ink, 5, 5), 0);
    assert_eq!(hard[5 * 20 + 5], 255);
    assert_eq!(hard[15 * 20 + 15], 0);
    let (ink, soft) = draw(2.0, 1.5);
    assert!(soft.iter().any(|&v| (1..255).contains(&v)));
    assert!(ink.iter().any(|&v| (1..255).contains(&v)));
    let (clear, same_mask) = draw(0.0, 1.5);
    assert_eq!(same_mask, soft);
    assert!(clear.iter().all(|&v| v == 0));
}

/// Each part of `drawing` is that part of the whole of it, also where it
/// is said to be even, and 16 bits round to the 8.
fn parts_fit(drawing: &impl Drawing, size: [u32; 2], channels: usize) {
    let all: Vec<u8> = drawing.each([0, 0, size[0], size[1]]);
    let mut even = 0;
    for side in [7, 32] {
        for y0 in (0..size[1]).step_by(side) {
            for x0 in (0..size[0]).step_by(side) {
                let x1 = (x0 + side as u32).min(size[0]);
                let y1 = (y0 + side as u32).min(size[1]);
                let rect = [x0, y0, x1, y1];
                let part: Vec<u8> = (y0..y1)
                    .flat_map(|y| {
                        let at = (y * size[0]) as usize * channels;
                        let [from, to] = [x0, x1].map(|x| at + x as usize * channels);
                        all[from..to].iter().copied()
                    })
                    .collect();
                assert_eq!(drawing.each::<u8>(rect), part, "{rect:?}");
                let fine: Vec<u16> = drawing.each(rect);
                for (fine, byte) in fine.iter().zip(&part) {
                    assert!((fine.level() - f32::from(*byte)).abs() <= 1.0, "{rect:?}");
                }
                if let Some(one) = drawing.even::<u8>(rect) {
                    even += 1;
                    assert!(part.chunks(channels).all(|pixel| pixel == one), "{rect:?}");
                    let one: Vec<u16> = drawing.even(rect).unwrap();
                    assert!(fine.chunks(channels).all(|pixel| pixel == one), "{rect:?}");
                }
            }
        }
    }
    assert!(even > 0, "nothing was known to be even");
}

#[test]
fn a_part_of_a_page_is_drawn_as_the_whole_of_it() {
    let scaled: Vec<Panel> = (panels().iter())
        .map(|panel| panel.iter().map(|[x, y]| [x * 5.0, y * 5.0]).collect())
        .collect();
    let styles = [line(6.0, 1.0), line(3.0, 0.0), line(0.0, 2.5)];
    for paper in [None, Some([223, 198, 156])] {
        let frames = Frames {
            panels: &scaled,
            styles: &styles,
            paper,
        };
        parts_fit(&frames, [200, 170], 4);
        parts_fit(&Cover(frames), [200, 170], 1);
    }
    let style = BalloonStyle {
        line: [200, 10, 10],
        fill: [250, 240, 200],
    };
    for line in [0.0, 3.0] {
        let shapes = &shapes();
        let balloons = Balloons {
            shapes,
            line,
            style,
        };
        parts_fit(&balloons, [240, 170], 4);
    }
}

#[test]
fn a_layout_is_clear_inside_with_its_line_and_the_paper_round_it() {
    let (panels, paper) = (panels(), [223, 198, 156]);
    let pixels = crate::manga::render_frames(&panels, 40, 32, 2.0, paper);
    for (i, pixel) in pixels.as_chunks::<4>().0.iter().enumerate() {
        let p = [(i % 40) as f32 + 0.5, (i / 40) as f32 + 0.5];
        let far = panels.iter().map(|panel| outside(panel, p));
        let d = far.fold(f32::INFINITY, f32::min);
        let ink = (1.5 - (d + 1.0).abs()).clamp(0.0, 1.0);
        let gutter = (d + 0.5).clamp(0.0, 1.0) * (1.0 - ink);
        assert!((f32::from(pixel[3]) - (ink + gutter) * 255.0).abs() <= 0.51);
        for (value, paper) in pixel.iter().zip(paper) {
            let wanted = f32::from(paper) * gutter / (ink + gutter).max(1e-6);
            assert!((f32::from(*value) - wanted).abs() <= 0.51, "{p:?}");
        }
    }
}

#[test]
fn balloons_are_filled_as_one_with_one_line_round_them() {
    let balloons = Balloons {
        shapes: &shapes(),
        line: 3.0,
        style: BalloonStyle::PLAIN,
    };
    let pixels = crate::manga::render_balloons(balloons.shapes, 240, 170, 3.0);
    for (i, pixel) in pixels.as_chunks::<4>().0.iter().enumerate() {
        let [x, y] = [i as u32 % 240, i as u32 / 240];
        let p = [x as f32 + 0.5, y as f32 + 0.5];
        // A shape shows nothing far outside of its box: its line past the
        // point of a tail ends there.
        let near = balloons.near([x, y, x + 1, y + 1]);
        let far = near.iter().map(|(shape, _)| shape.distance(p));
        let d = far.fold(f32::INFINITY, f32::min);
        let (fill, all) = ((0.5 - d).clamp(0.0, 1.0), (3.5 - d).clamp(0.0, 1.0));
        assert!((f32::from(pixel[3]) - all * 255.0).abs() <= 0.51, "{p:?}");
        if all > 0.0 {
            let shade = 255.0 * fill / all;
            assert!((f32::from(pixel[0]) - shade).abs() <= 0.51, "{p:?}");
        }
    }
}

#[test]
fn balloons_take_their_layer_colors_and_may_have_no_edge() {
    let shapes = [Shape::Ellipse([4.0, 4.0, 36.0, 28.0])];
    let style = BalloonStyle {
        line: [200, 10, 10],
        fill: [250, 240, 200],
    };
    let draw = |line: f32| {
        let balloons = Balloons {
            shapes: &shapes,
            line,
            style,
        };
        whole(&balloons, [40, 32])
    };
    let pixels = draw(3.0);
    let at = |x: usize, y: usize| pixels.as_chunks::<4>().0[y * 40 + x];
    assert_eq!(at(20, 16), [250, 240, 200, 255], "filled inside");
    assert_eq!(at(20, 2), [200, 10, 10, 255], "lined round the edge");
    assert_eq!(at(1, 1)[3], 0, "clear outside");
    // No edge: a line of 0 leaves the fill alone.
    let bare = draw(0.0);
    let full = bare
        .as_chunks::<4>()
        .0
        .iter()
        .filter(|pixel| pixel[3] == 255);
    assert!(full.clone().count() > 0);
    assert!(
        full.clone().all(|pixel| pixel[..3] == [250, 240, 200]),
        "only fill"
    );
    // The colors round-trip through the layer's properties.
    let mut layer = Entity::empty("Balloon", crate::manga::BALLOON);
    assert_eq!(BalloonStyle::of(&layer), BalloonStyle::PLAIN);
    for (key, value) in style.properties() {
        layer = layer.with_property(key, value);
    }
    assert_eq!(BalloonStyle::of(&layer), style);
}
