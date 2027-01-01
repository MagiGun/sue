//! Dithering: a pattern of two colors fixed to the picture's pixels, in
//! the Gradient tool, in Fill and with the Dither pen.

use super::*;
use sue_paint::gradient;

/// The colors of `pixels`, and how many have each.
fn colors(pixels: &[[u8; 4]]) -> std::collections::BTreeMap<[u8; 4], usize> {
    let mut out = std::collections::BTreeMap::new();
    for pixel in pixels {
        *out.entry(*pixel).or_insert(0) += 1;
    }
    out
}

#[test]
fn a_dithered_gradient_stays_two_colors_on_a_layer_and_as_one() {
    let mut art = Art::new("pixel-dither-gradient", 32, 24);
    art.command("subtool.gradient.Dither_Gradient");
    art.one_step(|art| art.stroke(&[[2.0, 12.0], [30.0, 12.0]]));
    let laid = art.pixels(art.top());
    let found = colors(&laid);
    assert_eq!(found.len(), 2, "{found:?}");
    assert!(found.keys().all(|pixel| pixel[3] == 255));
    assert!(found.values().all(|count| *count > 300), "{found:?}");
    art.shoot("gradient-dither", &laid);
}

#[test]
fn the_dither_pen_lays_every_other_pixel_and_strokes_fit() {
    let mut art = Art::new("pixel-dither-pen", 24, 16);
    art.command("subtool.pen.Dither_pen");
    art.one_step(|art| art.stroke(&[[6.3, 5.1], [17.8, 9.6]]));
    let ink = art.ink();
    for (y, row) in ink.iter().enumerate() {
        for (x, pixel) in row.chars().enumerate() {
            assert!(pixel == '.' || (x + y) % 2 == 0, "{x}, {y}: {ink:#?}");
        }
    }
    // One more over it, from elsewhere: the same pattern.
    art.stroke(&[[17.1, 4.4], [5.9, 11.3]]);
    let both = art.ink();
    for (row, before) in both.iter().zip(&ink) {
        for (pixel, was) in row.chars().zip(before.chars()) {
            assert!(was == '.' || pixel == '#');
        }
    }
    assert!(both.concat().matches('#').count() > ink.concat().matches('#').count());
    for (y, row) in both.iter().enumerate() {
        assert!(
            row.chars()
                .enumerate()
                .all(|(x, c)| c == '.' || (x + y) % 2 == 0)
        );
    }
    art.shoot("dither-pen", &art.pixels(art.top()));
}

#[test]
fn a_dither_fill_covers_half_the_area() {
    let mut art = Art::new("pixel-dither-fill", 24, 16);
    art.command("subtool.figure.Pixel_rectangle");
    art.stroke(&[[2.5, 2.5], [20.5, 12.5]]);
    let frame = art.ink();
    art.command("subtool.fill.Dither_fill");
    art.one_step(|art| art.stroke(&[[10.5, 7.5]]));
    let ink = art.ink();
    for (y, row) in ink.iter().enumerate().take(12).skip(3) {
        for x in 3..20 {
            assert_eq!(&row[x..=x] == "#", (x + y) % 2 == 0, "{x}, {y}");
        }
    }
    assert_eq!(ink[2], frame[2]);
    assert_eq!(ink[13], frame[13]);
    art.shoot("dither-fill", &art.pixels(art.top()));
}

#[test]
fn a_dithered_gradient_layer_shows_two_colors() {
    let look = gradient::Look {
        dither: Some(sue_brush::pixel::dither::Dither::Bayer8),
        ..gradient::Look::default()
    };
    let gradient = sue_paint::doc::Gradient {
        line: [[0.0, 0.0], [64.0, 0.0]],
        look,
    };
    let mut entity = sue_core::Entity::empty("Sky", sue_paint::doc::GRADIENT_LAYER);
    for (key, value) in gradient.properties() {
        entity = entity.with_property(key, value);
    }
    let back = sue_paint::doc::Gradient::of(&entity);
    assert_eq!(back, gradient, "kept in the document");
    for x in 0..64 {
        let [r, g, b, a] = back.at(x, 5);
        assert!((r == 0.0 || r == 1.0) && r == g && g == b && a == 1.0);
    }
}

#[test]
fn the_color_between_follows_the_picture_on_a_moved_layer_and_a_vector_layer() {
    let mut art = Art::new("pixel-dither-both", 24, 16);
    art.command("subtool.pen.Pixel_pen");
    art.stroke(&[[3.5, 3.5]]);
    art.command("tool.move_layer");
    art.stroke(&[[5.5, 5.5], [8.5, 7.5]]);
    art.command("subtool.pen.Dither_pen");
    art.click("Other color between");
    let fits = |pixels: &[[u8; 4]]| {
        let mut count = [0_usize; 2];
        for (i, pixel) in pixels.iter().enumerate() {
            let (x, y) = (i % 24, i / 24);
            if (x, y) == (6, 5) || pixel[3] == 0 {
                continue;
            }
            let second = (x + y) % 2;
            let wanted = [[0, 0, 0, 255], [255, 255, 255, 255]][second];
            assert_eq!(*pixel, wanted, "{x}, {y}");
            count[second] += 1;
        }
        assert!(
            count[0] > 20 && count[0].abs_diff(count[1]) < 12,
            "{count:?}"
        );
    };
    art.one_step(|art| art.stroke(&[[7.3, 9.1], [19.8, 11.6]]));
    fits(&art.pixels(art.top()));
    art.shoot("dither-pen-both", &art.pixels(art.top()));
    art.command("layer.new.vector");
    art.one_step(|art| art.stroke(&[[3.3, 9.1], [19.8, 3.6]]));
    fits(&art.pixels(art.top()));
}

#[test]
fn a_mask_takes_the_pattern_and_no_second_color() {
    let mut art = Art::new("pixel-dither-mask", 24, 16);
    art.command("select.all");
    art.command("edit.fill");
    art.command("layer.mask.outside");
    art.command("select.none");
    art.command("subtool.pen.Dither_pen");
    art.click("Other color between");
    art.command("color.transparent");
    let (layer, depth) = (art.pixels(art.top()), art.depth());
    art.stroke(&[[5.3, 8.1], [18.8, 8.6]]);
    assert_eq!(art.depth(), depth + 1);
    assert!(art.pixels(art.top()) == layer, "the layer is as it was");
    let mask = sue_paint::doc::mask_of(art.arena(), art.top()).unwrap();
    let mask = sue_paint::doc::raster(art.arena(), mask).unwrap();
    let mut hidden = 0;
    for (i, value) in mask.bytes().unwrap().iter().enumerate() {
        assert!(matches!(value, 0 | 255), "{value}");
        if *value == 0 {
            assert_eq!((i % 24 + i / 24) % 2, 0, "{i}");
            hidden += 1;
        }
    }
    assert!(hidden > 20, "{hidden}");
}
