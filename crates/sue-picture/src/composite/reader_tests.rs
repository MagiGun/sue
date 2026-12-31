//! A picture read piece by piece against the same picture composited at
//! once.

use sue_core::ReversibleTransaction;
use sue_core::txn::SetProperty;

use super::reader::Reader;
use super::tiles_tests::{Dice, busy_picture};
use super::{RenderOptions, render_view};
use crate::{doc, effects};

/// What people see, whatever is clipped, masked, foldered or corrected.
#[test]
fn a_picture_read_by_pieces_is_the_picture() {
    let size = [330, 290];
    for seed in 1..7 {
        let mut dice = Dice(seed * 0x9E37_79B9);
        let (mut arena, picture) = busy_picture(size, &mut dice);
        // Every other one has an effect that looks round each pixel.
        if seed % 2 == 0 {
            let layers = doc::layers(&arena, picture);
            let id = layers[1 + dice.below(layers.len() - 1)].id;
            SetProperty::new(id, effects::BORDER, true)
                .apply(&mut arena)
                .unwrap();
        }
        let options = RenderOptions::default();
        let reader = Reader::new(&arena, picture, options, None);
        let mut even = 0;
        for y in (0..size[1]).step_by(64) {
            for x in (0..size[0]).step_by(64) {
                let rect = [x, y, (x + 64).min(size[0]), (y + 64).min(size[1])];
                let shown = render_view(&arena, picture, rect, options, None);
                assert!(reader.read(rect) == shown, "seed {seed}, {rect:?}");
                if let Some(color) = reader.even(rect) {
                    even += 1;
                    let same = shown.as_chunks::<4>().0.iter().all(|pixel| *pixel == color);
                    assert!(same, "seed {seed}, {rect:?} is not all {color:?}");
                }
            }
        }
        assert!(seed % 2 == 0 || even <= 30, "{even}");
    }
}
