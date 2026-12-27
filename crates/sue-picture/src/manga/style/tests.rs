use super::*;
use crate::manga::{FRAME, rectangle, render_frame_folder, render_frames};

#[test]
fn original_frames_keep_their_mask_ink_and_paper_pixels() {
    let panels = [vec![[1.0, 1.0], [19.0, 1.0], [1.0, 19.0]]];
    let layer = Entity::empty("Frame", FRAME).with_property(BORDER, 2.0_f64);
    let mut lines = read(&layer, 1);
    let paper = [223, 198, 156];
    assert_eq!(
        render(&panels, [20; 2], &lines, Some(paper)),
        (render_frames(&panels, 20, 20, 2.0, paper), None)
    );
    for edge in [0.0, 0.9, 1.5, 2.5] {
        lines[0].edge = edge;
        let (pixels, mask) = render_frame_folder(&panels, [20; 2], 2.0, edge);
        assert_eq!(render(&panels, [20; 2], &lines, None), (pixels, Some(mask)));
    }
}

#[test]
fn the_two_sides_of_a_gutter_can_have_different_ink_and_masks() {
    let panels = [
        rectangle([2.0, 2.0], [14.0, 18.0]),
        rectangle([18.0, 2.0], [30.0, 18.0]),
    ];
    let red = Style {
        width: 3.0,
        color: [216, 30, 44],
        edge: 1.5,
    };
    let black = Style {
        width: 1.0,
        color: [0; 3],
        edge: 0.0,
    };
    let (pixels, mask) = render(&panels, [32, 20], &[red, black], None);
    let mask = mask.unwrap();
    let (original, hard) = render_frame_folder(&panels, [32, 20], 1.0, 0.0);
    for y in 0..20 {
        let start = y * 32 + 16;
        assert_eq!(&mask[start..start + 16], &hard[start..start + 16]);
        assert_eq!(
            &pixels[start * 4..(start + 16) * 4],
            &original[start * 4..(start + 16) * 4]
        );
    }
    let pixel = |x: usize| &pixels[(320 + x) * 4..(321 + x) * 4];
    assert_eq!(pixel(3), [216, 30, 44, 255]);
    assert!((1..255).contains(&mask[322]));
    assert!((1..255).contains(&pixel(4)[3]));
    assert_eq!(pixel(18), [0, 0, 0, 255]);
    assert_eq!(pixel(19), [0; 4]);
}

#[test]
fn a_missing_or_invalid_style_uses_the_layer_default_in_its_own_slot() {
    let red = Style {
        width: 4.5,
        color: [218, 29, 32],
        edge: 1.5,
    };
    let Value::List(mut saved) = encode(&[red]) else {
        unreachable!()
    };
    saved.insert(0, Value::Bool(false));
    let layer = Entity::empty("Frame", FRAME)
        .with_property(BORDER, 2.0_f64)
        .with_property(EDGE, 0.0_f64)
        .with_property(STYLES, Value::List(saved));
    let base = Style {
        width: 2.0,
        color: [0; 3],
        edge: 0.0,
    };
    assert_eq!(read(&layer, 3), [base, red, base]);
}
